-- =============================================================================
-- Phase 8a: Workflow automation — trigger → conditions → steps.
--
-- A workflow's draft definition is edited freely; publishing snapshots it
-- into workflow_versions, and every run is pinned to the version it started
-- with. Record events enqueue runs in the same transaction as the change
-- (a transactional outbox), so a run exists exactly when the change commits.
-- Workers claim due runs with SKIP LOCKED through a narrow SECURITY DEFINER
-- function (the only cross-tenant read), then execute each step in its own
-- tenant-scoped transaction together with its log line and the run's step
-- pointer, so a finished step is never repeated. Failed steps are retried
-- with exponential backoff; waits park the run until its time comes.
-- =============================================================================

INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('automation.workflows.view',   'automation', 'workflows', 'view',   'See workflows and their run history',          false),
    ('automation.workflows.manage', 'automation', 'workflows', 'manage', 'Build, publish, pause and retry workflows',    true);

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('admin',   'automation.workflows.view',   'company'),
    ('admin',   'automation.workflows.manage', 'company'),
    ('manager', 'automation.workflows.view',   'company');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'automation.%'
ON CONFLICT DO NOTHING;

CREATE TABLE workflows (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name            text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    description     text        CHECK (description IS NULL OR length(description) <= 500),
    -- Draft: { "trigger": {...}, "conditions": {...}, "steps": [...] }, validated by the app.
    definition      jsonb       NOT NULL CHECK (jsonb_typeof(definition) = 'object'),
    -- Denormalised from the published version for fast event matching.
    trigger_entity  text        CHECK (trigger_entity IN ('lead', 'customer', 'opportunity', 'task')),
    trigger_event   text,
    published_version integer,
    is_active       boolean     NOT NULL DEFAULT false,
    created_by      uuid        REFERENCES users (id),
    updated_by      uuid        REFERENCES users (id),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         integer     NOT NULL DEFAULT 1,
    deleted_at      timestamptz,
    UNIQUE (company_id, id),
    CHECK (NOT is_active OR published_version IS NOT NULL)
);
CREATE INDEX workflows_match_idx ON workflows (company_id, trigger_entity, trigger_event)
    WHERE is_active AND deleted_at IS NULL;
CREATE TRIGGER workflows_touch BEFORE UPDATE ON workflows FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE workflow_versions (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    workflow_id uuid        NOT NULL,
    number      integer     NOT NULL CHECK (number > 0),
    definition  jsonb       NOT NULL CHECK (jsonb_typeof(definition) = 'object'),
    published_by uuid       REFERENCES users (id),
    published_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE (workflow_id, number),
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, workflow_id) REFERENCES workflows (company_id, id) ON DELETE CASCADE
);

CREATE TABLE workflow_runs (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    workflow_id   uuid        NOT NULL,
    version_id    uuid        NOT NULL,
    -- What started it: the event and the record as it was then.
    event         text        NOT NULL,
    record_type   text        NOT NULL CHECK (record_type IN ('lead', 'customer', 'opportunity', 'task')),
    record_id     uuid        NOT NULL,
    payload       jsonb       NOT NULL CHECK (jsonb_typeof(payload) = 'object'),
    -- queued → running → succeeded | failed; retrying and waiting park the
    -- run until next_attempt_at; cancelled stops it for good.
    status        text        NOT NULL DEFAULT 'queued'
                  CHECK (status IN ('queued', 'running', 'waiting', 'retrying', 'succeeded', 'failed', 'cancelled')),
    next_step     integer     NOT NULL DEFAULT 0 CHECK (next_step >= 0),
    attempts      integer     NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    next_attempt_at timestamptz NOT NULL DEFAULT now(),
    locked_until  timestamptz,
    last_error    text,
    started_by    uuid        REFERENCES users (id),
    created_at    timestamptz NOT NULL DEFAULT now(),
    started_at    timestamptz,
    finished_at   timestamptz,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, workflow_id) REFERENCES workflows (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, version_id) REFERENCES workflow_versions (company_id, id) ON DELETE CASCADE
);
CREATE INDEX workflow_runs_due_idx ON workflow_runs (next_attempt_at)
    WHERE status IN ('queued', 'waiting', 'retrying', 'running');
CREATE INDEX workflow_runs_workflow_idx ON workflow_runs (company_id, workflow_id, created_at DESC);
CREATE INDEX workflow_runs_record_idx ON workflow_runs (company_id, record_type, record_id);

CREATE TABLE workflow_step_logs (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    run_id      uuid        NOT NULL,
    step_index  integer     NOT NULL CHECK (step_index >= 0),
    step_type   text        NOT NULL,
    attempt     integer     NOT NULL CHECK (attempt > 0),
    -- succeeded | failed | skipped | waiting
    status      text        NOT NULL CHECK (status IN ('succeeded', 'failed', 'skipped', 'waiting')),
    message     text        NOT NULL CHECK (length(message) <= 1000),
    output      jsonb       NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(output) = 'object'),
    duration_ms integer     NOT NULL DEFAULT 0 CHECK (duration_ms >= 0),
    created_at  timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (company_id, run_id) REFERENCES workflow_runs (company_id, id) ON DELETE CASCADE
);
CREATE INDEX workflow_step_logs_run_idx ON workflow_step_logs (run_id, created_at);

ALTER TABLE workflows          ENABLE ROW LEVEL SECURITY;
ALTER TABLE workflow_versions  ENABLE ROW LEVEL SECURITY;
ALTER TABLE workflow_runs      ENABLE ROW LEVEL SECURITY;
ALTER TABLE workflow_step_logs ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON workflows FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON workflow_versions FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON workflow_runs FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON workflow_step_logs FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT, UPDATE, DELETE ON workflows, workflow_versions, workflow_runs TO crm_app;
GRANT SELECT, INSERT ON workflow_step_logs TO crm_app;

-- Claim up to p_limit due runs for a worker: lock them for p_lease seconds
-- and return their ids, companies and the user they run as. Runs whose
-- lease expired (a crashed worker) become due again.
CREATE FUNCTION app_claim_workflow_runs(p_limit integer, p_lease integer)
RETURNS TABLE (id uuid, company_id uuid, run_as uuid)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    WITH due AS (
        SELECT r.id FROM workflow_runs r
         WHERE (r.status IN ('queued', 'waiting', 'retrying') AND r.next_attempt_at <= now())
            OR (r.status = 'running' AND r.locked_until < now())
         ORDER BY r.next_attempt_at
         LIMIT greatest(1, least(p_limit, 100))
         FOR UPDATE SKIP LOCKED
    )
    UPDATE workflow_runs r
       SET status = 'running',
           locked_until = now() + make_interval(secs => greatest(10, least(p_lease, 900))),
           started_at = coalesce(r.started_at, now())
      FROM due, workflows w
     WHERE r.id = due.id AND w.id = r.workflow_id
    RETURNING r.id, r.company_id, coalesce(w.updated_by, w.created_by);
$$;
REVOKE ALL ON FUNCTION app_claim_workflow_runs(integer, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_claim_workflow_runs(integer, integer) TO crm_app;
