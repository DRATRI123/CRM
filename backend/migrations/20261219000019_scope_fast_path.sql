-- Phase 12a: a fast path for record-scope checks.
--
-- app_scope_permits() ran a jsonb_to_recordset() sub-query for every row a
-- list touched (~6 µs a row), even for people whose access covers the whole
-- company. It is now an inlinable SQL expression: when the filter holds an
-- unrestricted company-wide coverage (a constant in each query), the planner
-- folds the whole call to `true`, drops the filter and can use index-only
-- scans. Every other filter falls through to the unchanged per-row check.

ALTER FUNCTION app_scope_permits(jsonb, uuid, uuid, uuid) RENAME TO app_scope_check;

CREATE FUNCTION app_scope_permits(p_filter jsonb, p_owner uuid, p_branch uuid, p_department uuid)
RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE
AS $$
    SELECT p_filter @> '[{"scope":"company","restrict_branch":null,"restrict_department":null}]'::jsonb
        OR app_scope_check(p_filter, p_owner, p_branch, p_department)
$$;

GRANT EXECUTE ON FUNCTION app_scope_permits(jsonb, uuid, uuid, uuid) TO crm_app;
