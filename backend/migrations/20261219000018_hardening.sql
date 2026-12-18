-- Phase 12a: hardening.
--   * key ids on every encrypted column (key rotation)
--   * audit_logs partitioned by month, with per-company retention
--   * idempotency keys for safe client retries

-- ---------------------------------------------------------------------------
-- Encryption key ids. NULL = written before rotation existed (any configured
-- key is tried); `crm-api rotate-keys` fills them in.
-- ---------------------------------------------------------------------------
ALTER TABLE webhooks            ADD COLUMN key_id text;
ALTER TABLE messaging_providers ADD COLUMN key_id text;

-- ---------------------------------------------------------------------------
-- Audit log: monthly range partitions on occurred_at. Nothing references
-- audit_logs.id, so the table is rebuilt in place.
-- ---------------------------------------------------------------------------
ALTER TABLE audit_logs RENAME TO audit_logs_unpartitioned;
ALTER INDEX audit_logs_company_time_idx RENAME TO audit_logs_unpartitioned_company_time_idx;
ALTER INDEX audit_logs_resource_idx RENAME TO audit_logs_unpartitioned_resource_idx;
ALTER INDEX audit_logs_actor_idx RENAME TO audit_logs_unpartitioned_actor_idx;
ALTER TABLE audit_logs_unpartitioned RENAME CONSTRAINT audit_logs_pkey TO audit_logs_unpartitioned_pkey;

CREATE TABLE audit_logs (
    id             uuid        NOT NULL DEFAULT gen_random_uuid(),
    company_id     uuid REFERENCES companies (id) ON DELETE SET NULL,
    actor_user_id  uuid REFERENCES users (id),
    actor_type     text        NOT NULL CHECK (actor_type IN ('user', 'system', 'service')),
    action         text        NOT NULL,
    resource_type  text        NOT NULL,
    resource_id    uuid,
    changes        jsonb       NOT NULL DEFAULT '{}'::jsonb,
    ip_address     inet,
    user_agent     text,
    request_id     text,
    occurred_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (id, occurred_at)
) PARTITION BY RANGE (occurred_at);
CREATE INDEX audit_logs_company_time_idx ON audit_logs (company_id, occurred_at DESC);
CREATE INDEX audit_logs_resource_idx ON audit_logs (company_id, resource_type, resource_id);
CREATE INDEX audit_logs_actor_idx ON audit_logs (actor_user_id, occurred_at DESC);
CREATE INDEX audit_logs_id_idx ON audit_logs (id);
-- Anything outside the monthly partitions (clock skew, very old imports).
CREATE TABLE audit_logs_default PARTITION OF audit_logs DEFAULT;

ALTER TABLE audit_logs ENABLE ROW LEVEL SECURITY;
CREATE POLICY audit_read ON audit_logs FOR SELECT TO crm_app
    USING (company_id = app_current_company());
CREATE POLICY audit_append ON audit_logs FOR INSERT TO crm_app
    WITH CHECK (company_id IS NOT DISTINCT FROM app_current_company());
GRANT SELECT, INSERT ON audit_logs TO crm_app;          -- append-only

-- Create the month partitions from `p_from` up to `p_months_ahead` months
-- after now. Idempotent; a month whose rows already sit in the default
-- partition is moved there first.
CREATE FUNCTION app_ensure_audit_partitions(p_months_ahead integer, p_from timestamptz DEFAULT NULL)
RETURNS integer
LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    m       timestamptz := date_trunc('month', coalesce(p_from, now()) AT TIME ZONE 'UTC') AT TIME ZONE 'UTC';
    stop    timestamptz := (date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC')
                           + make_interval(months => greatest(0, least(p_months_ahead, 24)));
    created integer := 0;
    name    text;
    moved   bigint;
BEGIN
    WHILE m <= stop LOOP
        name := 'audit_logs_' || to_char(m AT TIME ZONE 'UTC', 'YYYY_MM');
        IF to_regclass(name) IS NULL THEN
            -- Rows for this month in the default partition would block it.
            CREATE TEMP TABLE IF NOT EXISTS audit_move (LIKE audit_logs) ON COMMIT DROP;
            WITH gone AS (
                DELETE FROM audit_logs_default
                 WHERE occurred_at >= m AND occurred_at < m + interval '1 month' RETURNING *
            ) INSERT INTO audit_move SELECT * FROM gone;
            GET DIAGNOSTICS moved = ROW_COUNT;
            EXECUTE format('CREATE TABLE %I PARTITION OF audit_logs FOR VALUES FROM (%L) TO (%L)',
                           name, m, m + interval '1 month');
            IF moved > 0 THEN
                INSERT INTO audit_logs SELECT * FROM audit_move;
                TRUNCATE audit_move;
            END IF;
            created := created + 1;
        END IF;
        m := m + interval '1 month';
    END LOOP;
    RETURN created;
END
$$;
REVOKE ALL ON FUNCTION app_ensure_audit_partitions(integer, timestamptz) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_ensure_audit_partitions(integer, timestamptz) TO crm_app;

SELECT app_ensure_audit_partitions(3, (SELECT min(occurred_at) FROM audit_logs_unpartitioned));
INSERT INTO audit_logs SELECT * FROM audit_logs_unpartitioned;
DROP TABLE audit_logs_unpartitioned;

-- Retention: each company keeps its audit history for 1-10 years (default 7).
ALTER TABLE companies
    ADD COLUMN audit_retention_days integer NOT NULL DEFAULT 2555
        CHECK (audit_retention_days BETWEEN 365 AND 3650);

-- Delete audit entries past their company's retention (platform events: 7
-- years); whole month partitions older than the longest retention are
-- dropped. Returns rows deleted plus rows in dropped partitions.
CREATE FUNCTION app_prune_audit_logs()
RETURNS bigint
LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    total  bigint := 0;
    n      bigint;
    oldest timestamptz := now() - make_interval(days => 3650);
    p      record;
BEGIN
    FOR p IN
        SELECT c.relname, pg_get_expr(c.relpartbound, c.oid) AS bound
          FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
         WHERE i.inhparent = 'audit_logs'::regclass AND c.relname ~ '^audit_logs_\d{4}_\d{2}$'
    LOOP
        IF to_timestamp(substring(p.relname from 12), 'YYYY_MM') + interval '1 month' < oldest THEN
            EXECUTE format('SELECT count(*) FROM %I', p.relname) INTO n;
            EXECUTE format('DROP TABLE %I', p.relname);
            total := total + n;
        END IF;
    END LOOP;
    DELETE FROM audit_logs a
     USING companies c
     WHERE a.company_id = c.id AND a.occurred_at < now() - make_interval(days => c.audit_retention_days);
    GET DIAGNOSTICS n = ROW_COUNT;
    total := total + n;
    DELETE FROM audit_logs WHERE company_id IS NULL AND occurred_at < now() - interval '2555 days';
    GET DIAGNOSTICS n = ROW_COUNT;
    RETURN total + n;
END
$$;
REVOKE ALL ON FUNCTION app_prune_audit_logs() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_prune_audit_logs() TO crm_app;

-- ---------------------------------------------------------------------------
-- Idempotency keys. A client sends `Idempotency-Key` on a POST; a retry with
-- the same key and body gets the first response back instead of doing the
-- work twice. Scoped to the caller (user or API key); kept 24 hours. Only
-- reachable through the functions below.
-- ---------------------------------------------------------------------------
CREATE TABLE idempotency_keys (
    scope         text        NOT NULL,          -- `user:<uuid>` or `key:<uuid>`
    key           text        NOT NULL CHECK (char_length(key) BETWEEN 1 AND 255),
    request_hash  text        NOT NULL,          -- sha256 of method, path, company and body
    status_code   integer,                       -- NULL while the first request runs
    content_type  text,
    response_body bytea,
    created_at    timestamptz NOT NULL DEFAULT now(),
    completed_at  timestamptz,
    PRIMARY KEY (scope, key)
);
CREATE INDEX idempotency_keys_created_idx ON idempotency_keys (created_at);
REVOKE ALL ON idempotency_keys FROM crm_app;

-- `started` (go ahead), `replay` (with the stored response), `running`
-- (the first request is still in flight) or `mismatch` (same key, other body).
CREATE FUNCTION app_idempotency_begin(p_scope text, p_key text, p_hash text)
RETURNS TABLE (state text, status_code integer, content_type text, response_body bytea)
LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    k idempotency_keys%ROWTYPE;
BEGIN
    DELETE FROM idempotency_keys i
     WHERE i.scope = p_scope AND i.key = p_key
       AND (i.created_at < now() - interval '24 hours'
            -- A first attempt that died mid-flight frees the key after 5 minutes.
            OR (i.completed_at IS NULL AND i.created_at < now() - interval '5 minutes'));
    INSERT INTO idempotency_keys (scope, key, request_hash) VALUES (p_scope, p_key, p_hash)
        ON CONFLICT DO NOTHING;
    IF FOUND THEN
        RETURN QUERY SELECT 'started'::text, NULL::integer, NULL::text, NULL::bytea;
        RETURN;
    END IF;
    SELECT * INTO k FROM idempotency_keys i WHERE i.scope = p_scope AND i.key = p_key;
    IF k.request_hash <> p_hash THEN
        RETURN QUERY SELECT 'mismatch'::text, NULL::integer, NULL::text, NULL::bytea;
    ELSIF k.completed_at IS NULL THEN
        RETURN QUERY SELECT 'running'::text, NULL::integer, NULL::text, NULL::bytea;
    ELSE
        RETURN QUERY SELECT 'replay'::text, k.status_code, k.content_type, k.response_body;
    END IF;
END
$$;

CREATE FUNCTION app_idempotency_finish(p_scope text, p_key text, p_status integer, p_content_type text, p_body bytea)
RETURNS void
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    UPDATE idempotency_keys SET status_code = p_status, content_type = p_content_type, response_body = p_body,
                                completed_at = now()
     WHERE scope = p_scope AND key = p_key AND completed_at IS NULL;
$$;

-- Forget a key whose request failed in a way worth retrying (5xx, too large to keep).
CREATE FUNCTION app_idempotency_abort(p_scope text, p_key text)
RETURNS void
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    DELETE FROM idempotency_keys WHERE scope = p_scope AND key = p_key AND completed_at IS NULL;
$$;

CREATE FUNCTION app_prune_idempotency_keys()
RETURNS bigint
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    WITH gone AS (DELETE FROM idempotency_keys WHERE created_at < now() - interval '24 hours' RETURNING 1)
    SELECT count(*) FROM gone;
$$;

REVOKE ALL ON FUNCTION app_idempotency_begin(text, text, text), app_idempotency_finish(text, text, integer, text, bytea),
    app_idempotency_abort(text, text), app_prune_idempotency_keys() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_idempotency_begin(text, text, text), app_idempotency_finish(text, text, integer, text, bytea),
    app_idempotency_abort(text, text), app_prune_idempotency_keys() TO crm_app;

-- ---------------------------------------------------------------------------
-- Queue depths for /metrics (across all companies, numbers only).
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_queue_depths()
RETURNS TABLE (queue text, depth bigint, oldest_seconds double precision)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    SELECT 'workflow_runs', count(*),
           coalesce(extract(epoch FROM now() - min(next_attempt_at) FILTER (WHERE next_attempt_at <= now())), 0)
      FROM workflow_runs WHERE status IN ('queued', 'running', 'retrying', 'waiting')
    UNION ALL
    SELECT 'webhook_deliveries', count(*),
           coalesce(extract(epoch FROM now() - min(next_attempt_at) FILTER (WHERE next_attempt_at <= now())), 0)
      FROM webhook_deliveries WHERE status IN ('pending', 'sending')
    UNION ALL
    SELECT 'outbound_messages', count(*),
           coalesce(extract(epoch FROM now() - min(next_attempt_at) FILTER (WHERE next_attempt_at <= now())), 0)
      FROM outbound_messages WHERE status IN ('queued', 'sending')
    UNION ALL
    SELECT 'notification_emails', count(*), coalesce(extract(epoch FROM now() - min(created_at)), 0)
      FROM notifications WHERE email_status = 'pending'
    UNION ALL
    SELECT 'storage_trash', count(*), coalesce(extract(epoch FROM now() - min(queued_at)), 0)
      FROM storage_trash;
$$;
REVOKE ALL ON FUNCTION app_queue_depths() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_queue_depths() TO crm_app;
