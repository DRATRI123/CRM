-- =============================================================================
-- Phase 8b: Approvals — a workflow step that asks people to approve before
-- the run continues.
--
-- The `request_approval` step creates an approval_request with one
-- approval_steps row per approver and parks the run (status 'waiting',
-- next_attempt_at = the request's expiry, or never). A decision that settles
-- the request re-queues the run (approved) or ends it (rejected). Expiry is
-- noticed by the worker when the parked run comes due. Cancelling a run
-- withdraws its open requests.
-- =============================================================================

CREATE TABLE approval_requests (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    run_id        uuid        NOT NULL,
    step_index    integer     NOT NULL CHECK (step_index >= 0),
    workflow_id   uuid        NOT NULL,
    record_type   text        NOT NULL CHECK (record_type IN ('lead', 'customer', 'opportunity', 'task')),
    record_id     uuid        NOT NULL,
    record_label  text,
    title         text        NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    details       text        CHECK (details IS NULL OR length(details) <= 4000),
    -- any: the first decision settles it; all: everyone must approve (one
    -- rejection rejects); sequence: like all, one approver at a time in order.
    mode          text        NOT NULL CHECK (mode IN ('any', 'all', 'sequence')),
    status        text        NOT NULL DEFAULT 'pending'
                  CHECK (status IN ('pending', 'approved', 'rejected', 'expired', 'cancelled')),
    expires_at    timestamptz,
    decided_at    timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    UNIQUE (run_id, step_index),
    FOREIGN KEY (company_id, run_id) REFERENCES workflow_runs (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, workflow_id) REFERENCES workflows (company_id, id) ON DELETE CASCADE
);
CREATE INDEX approval_requests_status_idx ON approval_requests (company_id, status, created_at DESC);
CREATE TRIGGER approval_requests_touch BEFORE UPDATE ON approval_requests FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE approval_steps (
    id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id       uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    request_id       uuid        NOT NULL,
    position         integer     NOT NULL CHECK (position >= 0),
    approver_user_id uuid        NOT NULL REFERENCES users (id),
    decision         text        CHECK (decision IN ('approved', 'rejected')),
    comment          text        CHECK (comment IS NULL OR length(comment) <= 1000),
    decided_at       timestamptz,
    UNIQUE (request_id, position),
    UNIQUE (request_id, approver_user_id),
    CHECK ((decision IS NULL) = (decided_at IS NULL)),
    FOREIGN KEY (company_id, request_id) REFERENCES approval_requests (company_id, id) ON DELETE CASCADE
);
CREATE INDEX approval_steps_approver_idx ON approval_steps (company_id, approver_user_id) WHERE decision IS NULL;

ALTER TABLE approval_requests ENABLE ROW LEVEL SECURITY;
ALTER TABLE approval_steps    ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON approval_requests FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON approval_steps FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT, UPDATE ON approval_requests, approval_steps TO crm_app;

-- A cancelled run withdraws its open approval requests, whatever cancelled it
-- (a person, pausing or deleting the workflow).
CREATE FUNCTION app_withdraw_approvals() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE approval_requests SET status = 'cancelled', decided_at = now()
     WHERE run_id = NEW.id AND status = 'pending';
    RETURN NEW;
END $$;
CREATE TRIGGER workflow_runs_withdraw_approvals AFTER UPDATE OF status ON workflow_runs
    FOR EACH ROW WHEN (NEW.status = 'cancelled' AND OLD.status <> 'cancelled')
    EXECUTE FUNCTION app_withdraw_approvals();
