-- =============================================================================
-- Phase 9: Analytics & dashboards.
--
-- A dashboard is a grid of widgets; each widget stores a query spec over the
-- analytics catalog (validated by the API). Numbers are always computed with
-- the viewer's own permissions and scope, so sharing a dashboard shares its
-- layout, never data the viewer could not already see.
-- =============================================================================

INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('analytics.dashboards.view',  'analytics', 'dashboards', 'view',  'Use dashboards and build private ones',          false),
    ('analytics.dashboards.share', 'analytics', 'dashboards', 'share', 'Publish dashboards to the whole company',       false);

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('admin',    'analytics.dashboards.view',  'company'),
    ('admin',    'analytics.dashboards.share', 'company'),
    ('manager',  'analytics.dashboards.view',  'company'),
    ('manager',  'analytics.dashboards.share', 'company'),
    ('employee', 'analytics.dashboards.view',  'company');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'analytics.%'
ON CONFLICT DO NOTHING;

CREATE TABLE dashboards (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name          text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    description   text        CHECK (description IS NULL OR length(description) <= 500),
    owner_user_id uuid        NOT NULL REFERENCES users (id),
    -- Shared dashboards are listed for everyone and edited by people allowed to share.
    is_shared     boolean     NOT NULL DEFAULT false,
    created_by    uuid        REFERENCES users (id),
    updated_by    uuid        REFERENCES users (id),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       integer     NOT NULL DEFAULT 1,
    deleted_at    timestamptz,
    UNIQUE (company_id, id)
);
CREATE INDEX dashboards_list_idx ON dashboards (company_id, owner_user_id) WHERE deleted_at IS NULL;
CREATE TRIGGER dashboards_touch BEFORE UPDATE ON dashboards FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE dashboard_widgets (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    dashboard_id  uuid        NOT NULL,
    title         text        NOT NULL CHECK (length(title) BETWEEN 1 AND 120),
    viz           text        NOT NULL
                  CHECK (viz IN ('kpi', 'line', 'column', 'bar', 'donut', 'funnel', 'table', 'forecast')),
    -- { source, measure, date_field, range, group_by, filters, limit, compare }
    spec          jsonb       NOT NULL CHECK (jsonb_typeof(spec) = 'object'),
    position      integer     NOT NULL CHECK (position >= 0),
    width         smallint    NOT NULL DEFAULT 4 CHECK (width IN (3, 4, 6, 8, 12)),
    height        smallint    NOT NULL DEFAULT 1 CHECK (height BETWEEN 1 AND 3),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, dashboard_id) REFERENCES dashboards (company_id, id) ON DELETE CASCADE
);
CREATE INDEX dashboard_widgets_dashboard_idx ON dashboard_widgets (dashboard_id, position);
CREATE TRIGGER dashboard_widgets_touch BEFORE UPDATE ON dashboard_widgets FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- Each person's start dashboard per company.
CREATE TABLE dashboard_homes (
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    user_id       uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    dashboard_id  uuid        NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (company_id, user_id),
    FOREIGN KEY (company_id, dashboard_id) REFERENCES dashboards (company_id, id) ON DELETE CASCADE
);

ALTER TABLE dashboards        ENABLE ROW LEVEL SECURITY;
ALTER TABLE dashboard_widgets ENABLE ROW LEVEL SECURITY;
ALTER TABLE dashboard_homes   ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON dashboards FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON dashboard_widgets FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON dashboard_homes FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT, UPDATE, DELETE ON dashboards, dashboard_widgets, dashboard_homes TO crm_app;
