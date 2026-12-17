-- =============================================================================
-- Foundation schema: identity, tenancy, organisation structure, RBAC, audit.
--
-- Run by the migration role (crm_owner, table owner). The API runtime connects
-- as crm_app, which is NOT the owner and therefore is subject to every
-- Row-Level Security policy below. crm_owner credentials must never be given
-- to the API process.
-- =============================================================================

-- ---------------------------------------------------------------------------
-- Runtime role
-- ---------------------------------------------------------------------------
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'crm_app') THEN
        CREATE ROLE crm_app NOLOGIN NOBYPASSRLS;
    END IF;
END
$$;

GRANT USAGE ON SCHEMA public TO crm_app;

-- ---------------------------------------------------------------------------
-- Tenant / actor context helpers. Values are set per transaction with
-- set_config(..., is_local => true) by the API (see backend/src/db.rs).
-- Missing context yields NULL, which makes every policy evaluate to false.
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_current_company() RETURNS uuid
    LANGUAGE sql STABLE PARALLEL SAFE
AS $$ SELECT NULLIF(current_setting('app.company_id', true), '')::uuid $$;

CREATE FUNCTION app_current_user() RETURNS uuid
    LANGUAGE sql STABLE PARALLEL SAFE
AS $$ SELECT NULLIF(current_setting('app.user_id', true), '')::uuid $$;

CREATE FUNCTION app_touch_row() RETURNS trigger
    LANGUAGE plpgsql
AS $$
BEGIN
    NEW.updated_at := now();
    NEW.version := OLD.version + 1;
    RETURN NEW;
END
$$;

-- ---------------------------------------------------------------------------
-- Users (platform level — one identity, many companies)
-- ---------------------------------------------------------------------------
CREATE TABLE users (
    id                 uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    email              text        NOT NULL CHECK (email = lower(email) AND position('@' IN email) > 1),
    full_name          text        NOT NULL CHECK (length(full_name) BETWEEN 1 AND 200),
    display_name       text,
    phone              text,
    avatar_url         text,
    password_hash      text,                                 -- Argon2id PHC string (Phase 2)
    locale             text        NOT NULL DEFAULT 'en' CHECK (locale IN ('en', 'gu', 'hi')),
    timezone           text        NOT NULL DEFAULT 'Asia/Kolkata',
    status             text        NOT NULL DEFAULT 'active' CHECK (status IN ('invited', 'active', 'locked', 'disabled')),
    is_platform_admin  boolean     NOT NULL DEFAULT false,
    last_login_at      timestamptz,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    version            integer     NOT NULL DEFAULT 1,
    deleted_at         timestamptz
);
CREATE UNIQUE INDEX users_email_uq ON users (email) WHERE deleted_at IS NULL;
CREATE TRIGGER users_touch BEFORE UPDATE ON users FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Companies (tenants)
-- ---------------------------------------------------------------------------
CREATE TABLE companies (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name                 text        NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    legal_name           text,
    slug                 text        NOT NULL CHECK (slug ~ '^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$'),
    registration_number  text,
    tax_id               text,                               -- e.g. GSTIN
    email                text,
    phone                text,
    website              text,
    logo_url             text,
    brand_color          text        CHECK (brand_color IS NULL OR brand_color ~ '^#[0-9a-fA-F]{6}$'),
    timezone             text        NOT NULL DEFAULT 'Asia/Kolkata',
    currency             char(3)     NOT NULL DEFAULT 'INR',
    locale               text        NOT NULL DEFAULT 'en' CHECK (locale IN ('en', 'gu', 'hi')),
    address              jsonb       NOT NULL DEFAULT '{}'::jsonb,
    settings             jsonb       NOT NULL DEFAULT '{}'::jsonb,
    status               text        NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'suspended', 'archived')),
    created_by           uuid        REFERENCES users (id),
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now(),
    version              integer     NOT NULL DEFAULT 1,
    deleted_at           timestamptz
);
CREATE UNIQUE INDEX companies_slug_uq ON companies (slug) WHERE deleted_at IS NULL;
CREATE TRIGGER companies_touch BEFORE UPDATE ON companies FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Branches & departments (organisation structure, per company)
-- Composite (company_id, id) keys let child tables enforce, at the FK level,
-- that a referenced row belongs to the SAME company.
-- ---------------------------------------------------------------------------
CREATE TABLE branches (
    id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id       uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name             text        NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    code             text        NOT NULL CHECK (code ~ '^[A-Z0-9_-]{1,32}$'),
    is_headquarters  boolean     NOT NULL DEFAULT false,
    email            text,
    phone            text,
    timezone         text,
    address          jsonb       NOT NULL DEFAULT '{}'::jsonb,
    status           text        NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive')),
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          integer     NOT NULL DEFAULT 1,
    deleted_at       timestamptz,
    UNIQUE (company_id, id)
);
CREATE UNIQUE INDEX branches_code_uq ON branches (company_id, code) WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX branches_one_hq_uq ON branches (company_id) WHERE is_headquarters AND deleted_at IS NULL;
CREATE TRIGGER branches_touch BEFORE UPDATE ON branches FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE departments (
    id           uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id   uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    branch_id    uuid,                                       -- NULL = company-wide department
    parent_id    uuid,                                       -- unlimited hierarchy
    name         text        NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    code         text        NOT NULL CHECK (code ~ '^[A-Z0-9_-]{1,32}$'),
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      integer     NOT NULL DEFAULT 1,
    deleted_at   timestamptz,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, parent_id) REFERENCES departments (company_id, id),
    CHECK (parent_id IS DISTINCT FROM id)
);
CREATE UNIQUE INDEX departments_code_uq ON departments (company_id, code) WHERE deleted_at IS NULL;
CREATE INDEX departments_parent_idx ON departments (company_id, parent_id);
CREATE TRIGGER departments_touch BEFORE UPDATE ON departments FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Company memberships: a user's employment/relationship with one company.
-- One user may hold memberships in many companies with different roles.
-- ---------------------------------------------------------------------------
CREATE TABLE company_memberships (
    id                    uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id            uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    user_id               uuid        NOT NULL REFERENCES users (id),
    status                text        NOT NULL DEFAULT 'active' CHECK (status IN ('invited', 'active', 'suspended', 'left')),
    is_owner              boolean     NOT NULL DEFAULT false,
    employee_code         text,
    job_title             text,
    branch_id             uuid,
    department_id         uuid,
    reports_to_id         uuid,                              -- unlimited reporting hierarchy
    joined_on             date,
    left_on               date,
    created_at            timestamptz NOT NULL DEFAULT now(),
    updated_at            timestamptz NOT NULL DEFAULT now(),
    version               integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, user_id),
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id),
    FOREIGN KEY (company_id, reports_to_id) REFERENCES company_memberships (company_id, id),
    CHECK (reports_to_id IS DISTINCT FROM id)
);
CREATE UNIQUE INDEX memberships_employee_code_uq ON company_memberships (company_id, employee_code) WHERE employee_code IS NOT NULL;
CREATE INDEX memberships_user_idx ON company_memberships (user_id) WHERE status = 'active';
CREATE INDEX memberships_reports_to_idx ON company_memberships (company_id, reports_to_id);
CREATE TRIGGER memberships_touch BEFORE UPDATE ON company_memberships FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- RBAC
-- ---------------------------------------------------------------------------
-- Global catalog of permission keys (kept in sync with backend/src/authz/catalog.rs).
CREATE TABLE permissions (
    key           text PRIMARY KEY CHECK (key ~ '^[a-z_]+(\.[a-z_]+)+$'),
    module        text    NOT NULL,
    resource      text    NOT NULL,
    action        text    NOT NULL CHECK (action IN ('view', 'create', 'edit', 'delete', 'approve', 'export', 'assign', 'share', 'manage', 'configure')),
    description   text    NOT NULL,
    is_sensitive  boolean NOT NULL DEFAULT false
);

CREATE TABLE roles (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name          text        NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    description   text,
    template_key  text,                                      -- e.g. 'owner', 'admin' when cloned from a system template
    is_system     boolean     NOT NULL DEFAULT false,        -- system roles cannot be deleted
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    version       integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    UNIQUE (company_id, name)
);
CREATE TRIGGER roles_touch BEFORE UPDATE ON roles FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE role_permissions (
    company_id      uuid NOT NULL,
    role_id         uuid NOT NULL,
    permission_key  text NOT NULL REFERENCES permissions (key) ON UPDATE CASCADE,
    scope           text NOT NULL DEFAULT 'company' CHECK (scope IN ('own', 'team', 'department', 'branch', 'company')),
    PRIMARY KEY (role_id, permission_key),
    FOREIGN KEY (company_id, role_id) REFERENCES roles (company_id, id) ON DELETE CASCADE
);
CREATE INDEX role_permissions_company_idx ON role_permissions (company_id, role_id);

CREATE TABLE membership_roles (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id     uuid NOT NULL,
    membership_id  uuid NOT NULL,
    role_id        uuid NOT NULL,
    branch_id      uuid,                                     -- restrict role to one branch
    department_id  uuid,                                     -- restrict role to one department
    created_at     timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (company_id, membership_id) REFERENCES company_memberships (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, role_id) REFERENCES roles (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id)
);
CREATE UNIQUE INDEX membership_roles_uq
    ON membership_roles (membership_id, role_id, coalesce(branch_id, '00000000-0000-0000-0000-000000000000'::uuid),
                         coalesce(department_id, '00000000-0000-0000-0000-000000000000'::uuid));
CREATE INDEX membership_roles_lookup_idx ON membership_roles (company_id, membership_id);

-- ---------------------------------------------------------------------------
-- Audit log (append-only for the runtime role)
-- ---------------------------------------------------------------------------
CREATE TABLE audit_logs (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id     uuid REFERENCES companies (id) ON DELETE SET NULL,    -- NULL = platform-level event
    actor_user_id  uuid REFERENCES users (id),
    actor_type     text        NOT NULL CHECK (actor_type IN ('user', 'system', 'service')),
    action         text        NOT NULL,                     -- e.g. 'company.branch.created'
    resource_type  text        NOT NULL,
    resource_id    uuid,
    changes        jsonb       NOT NULL DEFAULT '{}'::jsonb,
    ip_address     inet,
    user_agent     text,
    request_id     text,
    occurred_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX audit_logs_company_time_idx ON audit_logs (company_id, occurred_at DESC);
CREATE INDEX audit_logs_resource_idx ON audit_logs (company_id, resource_type, resource_id);
CREATE INDEX audit_logs_actor_idx ON audit_logs (actor_user_id, occurred_at DESC);

-- ---------------------------------------------------------------------------
-- Row-Level Security
-- ---------------------------------------------------------------------------
ALTER TABLE users               ENABLE ROW LEVEL SECURITY;
ALTER TABLE companies           ENABLE ROW LEVEL SECURITY;
ALTER TABLE branches            ENABLE ROW LEVEL SECURITY;
ALTER TABLE departments         ENABLE ROW LEVEL SECURITY;
ALTER TABLE company_memberships ENABLE ROW LEVEL SECURITY;
ALTER TABLE roles               ENABLE ROW LEVEL SECURITY;
ALTER TABLE role_permissions    ENABLE ROW LEVEL SECURITY;
ALTER TABLE membership_roles    ENABLE ROW LEVEL SECURITY;
ALTER TABLE audit_logs          ENABLE ROW LEVEL SECURITY;

-- Memberships: a user sees their own memberships (company switcher) and,
-- inside a company context, every membership of that company.
CREATE POLICY memberships_visible ON company_memberships FOR SELECT TO crm_app
    USING (user_id = app_current_user() OR company_id = app_current_company());
CREATE POLICY memberships_write ON company_memberships FOR ALL TO crm_app
    USING (company_id = app_current_company())
    WITH CHECK (company_id = app_current_company());

-- Users: self, plus users who are members of the active company.
CREATE POLICY users_visible ON users FOR SELECT TO crm_app
    USING (
        id = app_current_user()
        OR EXISTS (SELECT 1 FROM company_memberships m
                   WHERE m.user_id = users.id AND m.company_id = app_current_company())
    );
CREATE POLICY users_update_self ON users FOR UPDATE TO crm_app
    USING (id = app_current_user()) WITH CHECK (id = app_current_user());

-- Companies: the active company, plus any company the user is an active member of.
CREATE POLICY companies_visible ON companies FOR SELECT TO crm_app
    USING (
        id = app_current_company()
        OR EXISTS (SELECT 1 FROM company_memberships m
                   WHERE m.company_id = companies.id
                     AND m.user_id = app_current_user()
                     AND m.status = 'active')
    );
CREATE POLICY companies_update_active ON companies FOR UPDATE TO crm_app
    USING (id = app_current_company()) WITH CHECK (id = app_current_company());

-- Plain tenant tables.
CREATE POLICY tenant_isolation ON branches FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON departments FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON roles FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON role_permissions FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON membership_roles FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());

-- Audit: read within the active company; insert only for the active company
-- (or a platform event with no company while no company context is set).
CREATE POLICY audit_read ON audit_logs FOR SELECT TO crm_app
    USING (company_id = app_current_company());
CREATE POLICY audit_append ON audit_logs FOR INSERT TO crm_app
    WITH CHECK (company_id IS NOT DISTINCT FROM app_current_company());

-- ---------------------------------------------------------------------------
-- Privileges for the runtime role
-- ---------------------------------------------------------------------------
GRANT SELECT, INSERT, UPDATE, DELETE ON
    users, companies, branches, departments, company_memberships,
    roles, role_permissions, membership_roles
TO crm_app;
GRANT SELECT ON permissions TO crm_app;
GRANT SELECT, INSERT ON audit_logs TO crm_app;          -- append-only
-- Creating users/companies happens through SECURITY DEFINER functions
-- (signup, company provisioning) added in Phases 2–3; direct INSERT is denied by RLS.
