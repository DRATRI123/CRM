-- Phase 12a: retention for operational logs (DATABASE.md → Retention).
--
-- Sign-in history and workflow run history are kept 180 days. Runs that are
-- still queued, running, waiting or retrying are never removed, nor runs that
-- raised an approval request (approvals are business records); step logs go
-- with their run (ON DELETE CASCADE).

CREATE INDEX login_events_time_idx ON login_events (occurred_at);
CREATE INDEX workflow_runs_finished_idx ON workflow_runs (finished_at)
    WHERE status IN ('succeeded', 'failed', 'cancelled');

CREATE FUNCTION app_prune_operational_logs()
RETURNS TABLE (login_events bigint, workflow_runs bigint)
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    v_logins bigint;
    v_runs bigint;
BEGIN
    DELETE FROM login_events e WHERE e.occurred_at < now() - interval '180 days';
    GET DIAGNOSTICS v_logins = ROW_COUNT;
    DELETE FROM workflow_runs r
     WHERE r.status IN ('succeeded', 'failed', 'cancelled')
       AND r.finished_at < now() - interval '180 days'
       AND NOT EXISTS (SELECT 1 FROM approval_requests a WHERE a.company_id = r.company_id AND a.run_id = r.id);
    GET DIAGNOSTICS v_runs = ROW_COUNT;
    RETURN QUERY SELECT v_logins, v_runs;
END;
$$;
REVOKE ALL ON FUNCTION app_prune_operational_logs() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_prune_operational_logs() TO crm_app;
