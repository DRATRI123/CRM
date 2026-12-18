-- =============================================================================
-- Phase 11b: integrations.
--
-- API keys: personal keys bound to one company. A key acts as its owner, with
-- the owner's current permissions in that company (never more), optionally
-- read-only, and stops working when it expires, is revoked, or the owner
-- leaves the company. Only a SHA-256 of the secret is stored.
--
-- Webhooks: company endpoints that receive record events (the same events
-- that start workflows), signed with a per-endpoint secret and retried with
-- back-off. Every attempt is logged for 30 days.
--
-- Messaging providers: SMS and WhatsApp accounts (Twilio, Meta WhatsApp
-- Cloud). Messages to leads and customers leave through an outbox drained by
-- the worker, so a slow provider never holds a request open.
--
-- Imports: a record of every CSV / Excel import (rows created, skipped and
-- rejected, with reasons).
-- =============================================================================

INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('integrations.api_keys.create',      'integrations', 'api_keys',  'create',    'Create personal API keys', true),
    ('integrations.api_keys.manage',      'integrations', 'api_keys',  'manage',    'See and revoke everyone''s API keys', true),
    ('integrations.webhooks.manage',      'integrations', 'webhooks',  'manage',    'Manage webhooks that send company data to other systems', true),
    ('integrations.providers.configure',  'integrations', 'providers', 'configure', 'Connect SMS and WhatsApp providers', true),
    ('integrations.messages.create',      'integrations', 'messages',  'create',    'Send SMS and WhatsApp messages to leads and customers', false),
    ('crm.imports.create',                'crm',          'imports',   'create',    'Import leads and customers from CSV or Excel files', false),
    ('crm.leads.export',                  'crm',          'leads',     'export',    'Export leads to CSV', true),
    ('crm.customers.export',              'crm',          'customers', 'export',    'Export customers to CSV', true);

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('admin',    'integrations.api_keys.create',     'company'),
    ('admin',    'integrations.api_keys.manage',     'company'),
    ('admin',    'integrations.webhooks.manage',     'company'),
    ('admin',    'integrations.providers.configure', 'company'),
    ('admin',    'integrations.messages.create',     'company'),
    ('admin',    'crm.imports.create',               'company'),
    ('admin',    'crm.leads.export',                 'company'),
    ('admin',    'crm.customers.export',             'company'),
    ('manager',  'integrations.api_keys.create',     'company'),
    ('manager',  'integrations.messages.create',     'branch'),
    ('manager',  'crm.imports.create',               'company'),
    ('manager',  'crm.leads.export',                 'branch'),
    ('manager',  'crm.customers.export',             'branch'),
    ('employee', 'integrations.messages.create',     'own');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system
   AND t.permission_key IN ('integrations.api_keys.create', 'integrations.api_keys.manage', 'integrations.webhooks.manage',
                            'integrations.providers.configure', 'integrations.messages.create', 'crm.imports.create',
                            'crm.leads.export', 'crm.customers.export')
ON CONFLICT DO NOTHING;

-- -----------------------------------------------------------------------------
-- API keys
-- -----------------------------------------------------------------------------

CREATE TABLE api_keys (
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    id            uuid        NOT NULL DEFAULT gen_random_uuid(),
    user_id       uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name          text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    -- Public part shown in lists (`crm_<prefix>_…`); globally unique.
    prefix        text        NOT NULL UNIQUE CHECK (prefix ~ '^[a-z0-9]{10}$'),
    secret_hash   text        NOT NULL CHECK (secret_hash ~ '^[0-9a-f]{64}$'),
    read_only     boolean     NOT NULL DEFAULT true,
    expires_at    timestamptz,
    last_used_at  timestamptz,
    revoked_at    timestamptz,
    revoked_by    uuid        REFERENCES users (id) ON DELETE SET NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (company_id, id)
);
CREATE INDEX api_keys_owner ON api_keys (company_id, user_id, created_at DESC);

ALTER TABLE api_keys ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON api_keys FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT ON api_keys TO crm_app;
GRANT UPDATE (revoked_at, revoked_by) ON api_keys TO crm_app;

-- Resolve a presented key before any company context exists. Returns nothing
-- for unknown, wrong, revoked or expired keys, or when the owner is no longer
-- an active member. Records use at most once a minute.
CREATE FUNCTION app_authenticate_api_key(p_prefix text, p_hash text)
RETURNS TABLE (id uuid, company_id uuid, user_id uuid, read_only boolean)
LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    k api_keys%ROWTYPE;
BEGIN
    SELECT * INTO k FROM api_keys a WHERE a.prefix = p_prefix;
    IF NOT FOUND OR k.secret_hash <> p_hash OR k.revoked_at IS NOT NULL
       OR (k.expires_at IS NOT NULL AND k.expires_at <= now()) THEN
        RETURN;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM company_memberships m JOIN users u ON u.id = m.user_id
                    WHERE m.company_id = k.company_id AND m.user_id = k.user_id
                      AND m.status = 'active' AND u.status = 'active') THEN
        RETURN;
    END IF;
    IF k.last_used_at IS NULL OR k.last_used_at < now() - interval '1 minute' THEN
        UPDATE api_keys a SET last_used_at = now() WHERE a.company_id = k.company_id AND a.id = k.id;
    END IF;
    RETURN QUERY SELECT k.id, k.company_id, k.user_id, k.read_only;
END;
$$;
REVOKE ALL ON FUNCTION app_authenticate_api_key(text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_authenticate_api_key(text, text) TO crm_app;

-- -----------------------------------------------------------------------------
-- Webhooks
-- -----------------------------------------------------------------------------

CREATE TABLE webhooks (
    company_id      uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    id              uuid        NOT NULL DEFAULT gen_random_uuid(),
    name            text        NOT NULL CHECK (char_length(name) BETWEEN 1 AND 80),
    url             text        NOT NULL CHECK (url ~ '^https?://' AND char_length(url) <= 500),
    -- `lead.created`, `opportunity.won`, …
    events          text[]      NOT NULL CHECK (cardinality(events) BETWEEN 1 AND 40),
    -- AES-256-GCM of the signing secret (data encryption key).
    secret_enc      bytea       NOT NULL,
    is_active       boolean     NOT NULL DEFAULT true,
    -- Deliveries that finally failed in a row; ten switch the endpoint off.
    failure_streak  integer     NOT NULL DEFAULT 0,
    disabled_reason text        CHECK (char_length(disabled_reason) <= 200),
    created_by      uuid        REFERENCES users (id) ON DELETE SET NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    deleted_at      timestamptz,
    PRIMARY KEY (company_id, id)
);
CREATE INDEX webhooks_active ON webhooks (company_id) WHERE is_active AND deleted_at IS NULL;

CREATE TABLE webhook_deliveries (
    company_id       uuid        NOT NULL,
    id               uuid        NOT NULL DEFAULT gen_random_uuid(),
    webhook_id       uuid        NOT NULL,
    event            text        NOT NULL CHECK (event ~ '^[a-z_]+\.[a-z_]+$'),
    payload          jsonb       NOT NULL,
    -- pending (waiting or retrying), sending (claimed), succeeded, failed (gave up).
    status           text        NOT NULL DEFAULT 'pending'
                                 CHECK (status IN ('pending', 'sending', 'succeeded', 'failed')),
    attempts         integer     NOT NULL DEFAULT 0,
    next_attempt_at  timestamptz NOT NULL DEFAULT now(),
    last_status_code integer,
    last_error       text        CHECK (char_length(last_error) <= 500),
    duration_ms      integer,
    created_at       timestamptz NOT NULL DEFAULT now(),
    finished_at      timestamptz,
    PRIMARY KEY (company_id, id),
    FOREIGN KEY (company_id, webhook_id) REFERENCES webhooks (company_id, id) ON DELETE CASCADE
);
CREATE INDEX webhook_deliveries_log ON webhook_deliveries (company_id, webhook_id, created_at DESC);
CREATE INDEX webhook_deliveries_due ON webhook_deliveries (next_attempt_at) WHERE status IN ('pending', 'sending');

ALTER TABLE webhooks           ENABLE ROW LEVEL SECURITY;
ALTER TABLE webhook_deliveries ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON webhooks FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON webhook_deliveries FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT, UPDATE ON webhooks TO crm_app;
GRANT SELECT, INSERT ON webhook_deliveries TO crm_app;
-- Redeliver: back to pending.
GRANT UPDATE (status, next_attempt_at, attempts) ON webhook_deliveries TO crm_app;

-- Worker: claim due deliveries with their endpoint. A claim is a two-minute
-- lease, so a crashed worker's deliveries are picked up again.
CREATE FUNCTION app_claim_webhook_deliveries(p_limit integer)
RETURNS TABLE (id uuid, company_id uuid, webhook_id uuid, event text, payload jsonb, attempts integer,
               url text, secret_enc bytea)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    WITH due AS (
        SELECT d.company_id, d.id FROM webhook_deliveries d
         WHERE d.status IN ('pending', 'sending') AND d.next_attempt_at <= now()
         ORDER BY d.next_attempt_at
         LIMIT greatest(1, least(p_limit, 100))
         FOR UPDATE SKIP LOCKED
    )
    UPDATE webhook_deliveries d
       SET status = 'sending', attempts = d.attempts + 1, next_attempt_at = now() + interval '2 minutes'
      FROM due, webhooks w
     WHERE d.company_id = due.company_id AND d.id = due.id
       AND w.company_id = d.company_id AND w.id = d.webhook_id AND w.is_active AND w.deleted_at IS NULL
    RETURNING d.id, d.company_id, d.webhook_id, d.event, d.payload, d.attempts, w.url, w.secret_enc;
$$;
REVOKE ALL ON FUNCTION app_claim_webhook_deliveries(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_claim_webhook_deliveries(integer) TO crm_app;

-- Worker: record an attempt. Retries after 1 min, 5 min, 30 min, 2 h, 6 h and
-- 12 h; after the seventh attempt the delivery fails, and ten failed
-- deliveries in a row switch the endpoint off.
CREATE FUNCTION app_finish_webhook_delivery(p_company uuid, p_id uuid, p_ok boolean, p_status integer,
                                            p_error text, p_duration_ms integer)
RETURNS void
LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    d webhook_deliveries%ROWTYPE;
    v_delays interval[] := ARRAY[interval '1 minute', interval '5 minutes', interval '30 minutes',
                                 interval '2 hours', interval '6 hours', interval '12 hours'];
BEGIN
    SELECT * INTO d FROM webhook_deliveries WHERE company_id = p_company AND id = p_id FOR UPDATE;
    IF NOT FOUND OR d.status <> 'sending' THEN
        RETURN;
    END IF;
    IF p_ok THEN
        UPDATE webhook_deliveries SET status = 'succeeded', last_status_code = p_status, last_error = NULL,
               duration_ms = p_duration_ms, finished_at = now()
         WHERE company_id = p_company AND id = p_id;
        UPDATE webhooks SET failure_streak = 0 WHERE company_id = p_company AND id = d.webhook_id;
    ELSIF d.attempts >= 7 OR d.event = 'test.ping' THEN
        UPDATE webhook_deliveries SET status = 'failed', last_status_code = p_status, last_error = left(p_error, 500),
               duration_ms = p_duration_ms, finished_at = now()
         WHERE company_id = p_company AND id = p_id;
        IF d.event <> 'test.ping' THEN
            UPDATE webhooks SET failure_streak = failure_streak + 1,
                   is_active = CASE WHEN failure_streak + 1 >= 10 THEN false ELSE is_active END,
                   disabled_reason = CASE WHEN failure_streak + 1 >= 10
                                          THEN 'Switched off after 10 failed deliveries in a row'
                                          ELSE disabled_reason END
             WHERE company_id = p_company AND id = d.webhook_id;
        END IF;
    ELSE
        UPDATE webhook_deliveries SET status = 'pending', last_status_code = p_status, last_error = left(p_error, 500),
               duration_ms = p_duration_ms, next_attempt_at = now() + v_delays[least(d.attempts, 6)]
         WHERE company_id = p_company AND id = p_id;
    END IF;
END;
$$;
REVOKE ALL ON FUNCTION app_finish_webhook_delivery(uuid, uuid, boolean, integer, text, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_finish_webhook_delivery(uuid, uuid, boolean, integer, text, integer) TO crm_app;

-- -----------------------------------------------------------------------------
-- Messaging providers and the message outbox
-- -----------------------------------------------------------------------------

CREATE TABLE messaging_providers (
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    id            uuid        NOT NULL DEFAULT gen_random_uuid(),
    channel       text        NOT NULL CHECK (channel IN ('sms', 'whatsapp')),
    provider      text        NOT NULL CHECK (provider IN ('twilio', 'meta_whatsapp')),
    label         text        NOT NULL CHECK (char_length(label) BETWEEN 1 AND 80),
    -- Non-secret settings: account SID / sender number / phone number id.
    settings      jsonb       NOT NULL DEFAULT '{}',
    -- AES-256-GCM of the auth token or access token.
    secret_enc    bytea       NOT NULL,
    is_active     boolean     NOT NULL DEFAULT true,
    last_test_at  timestamptz,
    last_test_ok  boolean,
    last_error    text        CHECK (char_length(last_error) <= 500),
    created_by    uuid        REFERENCES users (id) ON DELETE SET NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (company_id, id),
    CHECK (provider <> 'meta_whatsapp' OR channel = 'whatsapp')
);
-- One provider per channel.
CREATE UNIQUE INDEX messaging_providers_channel ON messaging_providers (company_id, channel);

CREATE TABLE outbound_messages (
    company_id          uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    id                  uuid        NOT NULL DEFAULT gen_random_uuid(),
    -- NULL once the provider is disconnected (the log stays).
    provider_id         uuid,
    channel             text        NOT NULL CHECK (channel IN ('sms', 'whatsapp')),
    record_type         text        CHECK (record_type IN ('lead', 'customer')),
    record_id           uuid,
    to_number           text        NOT NULL CHECK (to_number ~ '^\+[1-9][0-9]{6,14}$'),
    body                text        NOT NULL CHECK (char_length(body) BETWEEN 1 AND 1600),
    -- queued, sending (claimed), sent (accepted by the provider), failed.
    status              text        NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'sending', 'sent', 'failed')),
    attempts            integer     NOT NULL DEFAULT 0,
    next_attempt_at     timestamptz NOT NULL DEFAULT now(),
    provider_message_id text        CHECK (char_length(provider_message_id) <= 120),
    error               text        CHECK (char_length(error) <= 500),
    sent_by             uuid        REFERENCES users (id) ON DELETE SET NULL,
    created_at          timestamptz NOT NULL DEFAULT now(),
    sent_at             timestamptz,
    PRIMARY KEY (company_id, id),
    FOREIGN KEY (company_id, provider_id) REFERENCES messaging_providers (company_id, id) ON DELETE SET NULL (provider_id),
    CHECK ((record_type IS NULL) = (record_id IS NULL))
);
CREATE INDEX outbound_messages_record ON outbound_messages (company_id, record_type, record_id, created_at DESC);
CREATE INDEX outbound_messages_due ON outbound_messages (next_attempt_at) WHERE status IN ('queued', 'sending');

ALTER TABLE messaging_providers ENABLE ROW LEVEL SECURITY;
ALTER TABLE outbound_messages   ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON messaging_providers FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON outbound_messages FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT, UPDATE, DELETE ON messaging_providers TO crm_app;
GRANT SELECT, INSERT ON outbound_messages TO crm_app;
-- Disconnecting a provider fails what is still waiting.
GRANT UPDATE (status, error) ON outbound_messages TO crm_app;

-- Worker: claim due messages with their provider (two-minute lease).
CREATE FUNCTION app_claim_outbound_messages(p_limit integer)
RETURNS TABLE (id uuid, company_id uuid, channel text, to_number text, body text, attempts integer,
               provider text, settings jsonb, secret_enc bytea)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    WITH due AS (
        SELECT m.company_id, m.id FROM outbound_messages m
         WHERE m.status IN ('queued', 'sending') AND m.next_attempt_at <= now()
         ORDER BY m.next_attempt_at
         LIMIT greatest(1, least(p_limit, 100))
         FOR UPDATE SKIP LOCKED
    )
    UPDATE outbound_messages m
       SET status = 'sending', attempts = m.attempts + 1, next_attempt_at = now() + interval '2 minutes'
      FROM due, messaging_providers p
     WHERE m.company_id = due.company_id AND m.id = due.id
       AND p.company_id = m.company_id AND p.id = m.provider_id AND p.is_active
    RETURNING m.id, m.company_id, m.channel, m.to_number, m.body, m.attempts, p.provider, p.settings, p.secret_enc;
$$;
REVOKE ALL ON FUNCTION app_claim_outbound_messages(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_claim_outbound_messages(integer) TO crm_app;

-- Worker: record the outcome. Temporary failures (p_retry) are tried again
-- after 1 and 5 minutes; anything else fails at once with the provider's
-- reason. A message stopped by an inactive provider fails too.
CREATE FUNCTION app_finish_outbound_message(p_company uuid, p_id uuid, p_ok boolean, p_retry boolean,
                                            p_provider_message_id text, p_error text)
RETURNS void
LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    m outbound_messages%ROWTYPE;
BEGIN
    SELECT * INTO m FROM outbound_messages WHERE company_id = p_company AND id = p_id FOR UPDATE;
    IF NOT FOUND OR m.status <> 'sending' THEN
        RETURN;
    END IF;
    IF p_ok THEN
        UPDATE outbound_messages SET status = 'sent', provider_message_id = left(p_provider_message_id, 120),
               error = NULL, sent_at = now()
         WHERE company_id = p_company AND id = p_id;
    ELSIF p_retry AND m.attempts < 3 THEN
        UPDATE outbound_messages SET status = 'queued', error = left(p_error, 500),
               next_attempt_at = now() + CASE WHEN m.attempts = 1 THEN interval '1 minute' ELSE interval '5 minutes' END
         WHERE company_id = p_company AND id = p_id;
    ELSE
        UPDATE outbound_messages SET status = 'failed', error = left(p_error, 500)
         WHERE company_id = p_company AND id = p_id;
    END IF;
END;
$$;
REVOKE ALL ON FUNCTION app_finish_outbound_message(uuid, uuid, boolean, boolean, text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_finish_outbound_message(uuid, uuid, boolean, boolean, text, text) TO crm_app;

-- Worker housekeeping: webhook deliveries are kept for 30 days.
CREATE FUNCTION app_prune_webhook_deliveries()
RETURNS integer
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    WITH gone AS (DELETE FROM webhook_deliveries
                   WHERE created_at < now() - interval '30 days' AND status IN ('succeeded', 'failed') RETURNING 1)
    SELECT count(*)::integer FROM gone;
$$;
REVOKE ALL ON FUNCTION app_prune_webhook_deliveries() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_prune_webhook_deliveries() TO crm_app;

-- -----------------------------------------------------------------------------
-- Imports
-- -----------------------------------------------------------------------------

CREATE TABLE imports (
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    id          uuid        NOT NULL DEFAULT gen_random_uuid(),
    entity      text        NOT NULL CHECK (entity IN ('lead', 'customer')),
    file_name   text        CHECK (char_length(file_name) <= 200),
    total       integer     NOT NULL CHECK (total >= 0),
    created     integer     NOT NULL CHECK (created >= 0),
    skipped     integer     NOT NULL CHECK (skipped >= 0),
    rejected    integer     NOT NULL CHECK (rejected >= 0),
    -- First 500 problems: [{row, field, message}].
    problems    jsonb       NOT NULL DEFAULT '[]',
    created_by  uuid        NOT NULL REFERENCES users (id),
    created_at  timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (company_id, id)
);
CREATE INDEX imports_recent ON imports (company_id, created_at DESC);
ALTER TABLE imports ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON imports FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT ON imports TO crm_app;
