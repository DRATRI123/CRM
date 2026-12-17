-- =============================================================================
-- Phase 7a: No-code modules — admin-defined modules with typed fields (formula
-- and relationship included), a form layout with conditional fields, records
-- stored as validated JSON, and saved views with filters, columns, sort and
-- conditional formatting.
-- =============================================================================

-- ---------------------------------------------------------------------------
-- Permission catalog (must match backend/src/authz/catalog.rs)
-- ---------------------------------------------------------------------------
INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('custom.modules.manage', 'custom', 'modules', 'manage', 'Build modules: fields, forms and settings',      true),
    ('custom.records.view',   'custom', 'records', 'view',   'View records in custom modules',                 false),
    ('custom.records.create', 'custom', 'records', 'create', 'Create records in custom modules',               false),
    ('custom.records.edit',   'custom', 'records', 'edit',   'Edit records in custom modules',                 false),
    ('custom.records.delete', 'custom', 'records', 'delete', 'Delete records in custom modules',               true),
    ('custom.views.share',    'custom', 'views',   'share',  'Share saved views with everyone in the company', false);

INSERT INTO role_template_permissions (template_key, permission_key, scope)
SELECT 'admin', key, 'company' FROM permissions WHERE module = 'custom';

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('manager',  'custom.records.view',   'team'),
    ('manager',  'custom.records.create', 'team'),
    ('manager',  'custom.records.edit',   'team'),
    ('manager',  'custom.views.share',    'company'),
    ('employee', 'custom.records.view',   'own'),
    ('employee', 'custom.records.create', 'own'),
    ('employee', 'custom.records.edit',   'own');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'custom.%'
ON CONFLICT DO NOTHING;

-- ---------------------------------------------------------------------------
-- Modules and their fields
-- ---------------------------------------------------------------------------
CREATE TABLE custom_modules (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    -- URL-safe identifier, stable once records exist.
    key             text        NOT NULL CHECK (key ~ '^[a-z][a-z0-9_]{1,39}$'),
    name            text        NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    plural_name     text        NOT NULL CHECK (length(plural_name) BETWEEN 1 AND 60),
    description     text        CHECK (description IS NULL OR length(description) <= 500),
    icon            text        NOT NULL DEFAULT 'box' CHECK (icon ~ '^[a-z][a-z0-9-]{0,30}$'),
    color           text        NOT NULL DEFAULT '#0f766e' CHECK (color ~ '^#[0-9a-f]{6}$'),
    -- Records are numbered PREFIX-0001.
    number_prefix   text        NOT NULL CHECK (number_prefix ~ '^[A-Z][A-Z0-9]{0,7}$'),
    next_number     integer     NOT NULL DEFAULT 1 CHECK (next_number > 0),
    -- Field whose value names a record (else its number).
    title_field_key text,
    -- Form layout: [{ "title": text|null, "columns": 1|2, "fields": [key, …] }, …].
    layout          jsonb       NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(layout) = 'array'),
    is_active       boolean     NOT NULL DEFAULT true,
    created_by      uuid        REFERENCES users (id),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         integer     NOT NULL DEFAULT 1,
    deleted_at      timestamptz,
    UNIQUE (company_id, id)
);
CREATE UNIQUE INDEX custom_modules_key_uq ON custom_modules (company_id, key) WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX custom_modules_prefix_uq ON custom_modules (company_id, number_prefix) WHERE deleted_at IS NULL;
-- next_number changes on every new record and must not cause edit conflicts.
CREATE FUNCTION app_touch_custom_module_row() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (to_jsonb(NEW) - 'next_number' - 'updated_at' - 'version')
       IS DISTINCT FROM (to_jsonb(OLD) - 'next_number' - 'updated_at' - 'version') THEN
        NEW.updated_at := now();
        NEW.version := OLD.version + 1;
    ELSE
        NEW.updated_at := OLD.updated_at;
        NEW.version := OLD.version;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER custom_modules_touch BEFORE UPDATE ON custom_modules
    FOR EACH ROW EXECUTE FUNCTION app_touch_custom_module_row();

CREATE TABLE custom_fields (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    module_id   uuid        NOT NULL,
    -- Key inside records' data, unique within a module.
    key         text        NOT NULL CHECK (key ~ '^[a-z][a-z0-9_]{0,39}$'),
    label       text        NOT NULL CHECK (length(label) BETWEEN 1 AND 80),
    field_type  text        NOT NULL CHECK (field_type IN (
                    'text', 'textarea', 'number', 'currency', 'percent', 'date', 'datetime',
                    'boolean', 'select', 'multi_select', 'email', 'phone', 'url',
                    'user', 'relation', 'formula')),
    required    boolean     NOT NULL DEFAULT false,
    is_unique   boolean     NOT NULL DEFAULT false,
    help_text   text        CHECK (help_text IS NULL OR length(help_text) <= 200),
    -- Type settings (choices, decimals, currency, min/max, formula expression,
    -- relation target) and an optional visibility rule; validated by the app.
    options     jsonb       NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(options) = 'object'),
    position    integer     NOT NULL DEFAULT 0,
    archived_at timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    UNIQUE (module_id, key),
    FOREIGN KEY (company_id, module_id) REFERENCES custom_modules (company_id, id) ON DELETE CASCADE,
    CHECK (NOT (is_unique AND field_type IN ('boolean', 'multi_select', 'formula', 'textarea')))
);
CREATE INDEX custom_fields_module_idx ON custom_fields (module_id, position);
CREATE TRIGGER custom_fields_touch BEFORE UPDATE ON custom_fields FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Records
-- ---------------------------------------------------------------------------
CREATE TABLE custom_records (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id     uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    module_id      uuid        NOT NULL,
    number         integer     NOT NULL CHECK (number > 0),
    -- Field values keyed by field key, validated against the module's fields.
    data           jsonb       NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(data) = 'object'),
    -- Display name derived from the title field (else the number), for search and links.
    title          text        NOT NULL CHECK (length(title) BETWEEN 1 AND 300),
    owner_user_id  uuid        REFERENCES users (id),
    branch_id      uuid,
    department_id  uuid,
    created_by     uuid        REFERENCES users (id),
    updated_by     uuid        REFERENCES users (id),
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    version        integer     NOT NULL DEFAULT 1,
    deleted_at     timestamptz,
    UNIQUE (company_id, id),
    UNIQUE (module_id, number),
    FOREIGN KEY (company_id, module_id) REFERENCES custom_modules (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id)
);
CREATE INDEX custom_records_module_idx ON custom_records (module_id, created_at DESC) WHERE deleted_at IS NULL;
CREATE INDEX custom_records_owner_idx ON custom_records (company_id, owner_user_id) WHERE deleted_at IS NULL;
CREATE INDEX custom_records_data_idx ON custom_records USING gin (data jsonb_path_ops);
CREATE TRIGGER custom_records_touch BEFORE UPDATE ON custom_records FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Saved views
-- ---------------------------------------------------------------------------
CREATE TABLE custom_views (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    module_id   uuid        NOT NULL,
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    -- Private to its owner unless shared.
    owner_user_id uuid      NOT NULL REFERENCES users (id),
    is_shared   boolean     NOT NULL DEFAULT false,
    -- { columns: [key], filters: [{field, op, value}], sort: {field, dir},
    --   formatting: [{field, op, value, tone, whole_row}] }; validated by the app.
    config      jsonb       NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(config) = 'object'),
    position    integer     NOT NULL DEFAULT 0,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, module_id) REFERENCES custom_modules (company_id, id) ON DELETE CASCADE
);
CREATE INDEX custom_views_module_idx ON custom_views (module_id, position);
CREATE TRIGGER custom_views_touch BEFORE UPDATE ON custom_views FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Row-level security
-- ---------------------------------------------------------------------------
ALTER TABLE custom_modules ENABLE ROW LEVEL SECURITY;
ALTER TABLE custom_fields  ENABLE ROW LEVEL SECURITY;
ALTER TABLE custom_records ENABLE ROW LEVEL SECURITY;
ALTER TABLE custom_views   ENABLE ROW LEVEL SECURITY;

CREATE POLICY tenant_isolation ON custom_modules FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON custom_fields FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON custom_records FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON custom_views FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());

GRANT SELECT, INSERT, UPDATE, DELETE ON custom_modules, custom_fields, custom_records, custom_views TO crm_app;
