-- =============================================================================
-- Phase 3: company provisioning, role templates, invitations, owner overview
-- and the SQL side of permission scopes.
-- =============================================================================

-- ---------------------------------------------------------------------------
-- Role templates (global catalog). Provisioning copies them into each new
-- company as system roles; later phases add their module's grants here AND
-- backfill existing system roles with the same template_key.
-- ---------------------------------------------------------------------------
CREATE TABLE role_templates (
    key          text PRIMARY KEY CHECK (key ~ '^[a-z_]+$'),
    name         text    NOT NULL,
    description  text    NOT NULL,
    sort_order   integer NOT NULL
);

CREATE TABLE role_template_permissions (
    template_key    text NOT NULL REFERENCES role_templates (key) ON DELETE CASCADE,
    permission_key  text NOT NULL REFERENCES permissions (key) ON UPDATE CASCADE ON DELETE CASCADE,
    scope           text NOT NULL CHECK (scope IN ('own', 'team', 'department', 'branch', 'company')),
    PRIMARY KEY (template_key, permission_key)
);

INSERT INTO role_templates (key, name, description, sort_order) VALUES
    ('admin',    'Administrator', 'Full access to every module. Cannot transfer ownership.', 1),
    ('manager',  'Manager',       'Sees the whole organisation and manages their own team.', 2),
    ('employee', 'Employee',      'Sees the organisation structure and colleagues.',        3);

INSERT INTO role_template_permissions (template_key, permission_key, scope)
SELECT 'admin', key, 'company' FROM permissions;

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('manager',  'company.profile.view',     'company'),
    ('manager',  'company.branches.view',    'company'),
    ('manager',  'company.departments.view', 'company'),
    ('manager',  'company.members.view',     'company'),
    ('manager',  'company.members.edit',     'team'),
    ('manager',  'company.roles.view',       'company'),
    ('employee', 'company.profile.view',     'company'),
    ('employee', 'company.branches.view',    'company'),
    ('employee', 'company.departments.view', 'company'),
    ('employee', 'company.members.view',     'company');

GRANT SELECT ON role_templates, role_template_permissions TO crm_app;

-- ---------------------------------------------------------------------------
-- Invitations
-- ---------------------------------------------------------------------------
CREATE TABLE company_invitations (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id     uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    email          text        NOT NULL CHECK (email = lower(email) AND position('@' IN email) > 1),
    role_id        uuid,
    branch_id      uuid,
    department_id  uuid,
    job_title      text        CHECK (job_title IS NULL OR length(job_title) <= 120),
    token_hash     bytea       NOT NULL UNIQUE,              -- SHA-256 of the emailed token
    status         text        NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'accepted', 'revoked')),
    invited_by     uuid        REFERENCES users (id),
    accepted_by    uuid        REFERENCES users (id),
    expires_at     timestamptz NOT NULL,
    accepted_at    timestamptz,
    revoked_at     timestamptz,
    created_at     timestamptz NOT NULL DEFAULT now(),
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, role_id) REFERENCES roles (company_id, id) ON DELETE SET NULL (role_id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id)
);
-- At most one live invitation per address and company.
CREATE UNIQUE INDEX invitations_pending_uq ON company_invitations (company_id, email) WHERE status = 'pending';
CREATE INDEX invitations_company_idx ON company_invitations (company_id, created_at DESC);

ALTER TABLE company_invitations ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON company_invitations FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT, UPDATE ON company_invitations TO crm_app;

-- ---------------------------------------------------------------------------
-- Scope filter: evaluates the coverages of an access decision (built by
-- authz::ScopeFilter in the API) against a row's owner/branch/department,
-- so list endpoints return only the rows the caller may see.
--
-- filter = [{"scope": "company|branch|department|team|own",
--            "restrict_branch": uuid|null, "restrict_department": uuid|null,
--            "home_branch": uuid|null, "home_department": uuid|null,
--            "users": [uuid, ...]}]
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_scope_permits(p_filter jsonb, p_owner uuid, p_branch uuid, p_department uuid)
RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE
AS $$
    SELECT EXISTS (
        SELECT 1
          FROM jsonb_to_recordset(p_filter) AS c(scope text, restrict_branch uuid, restrict_department uuid,
                                                 home_branch uuid, home_department uuid, users uuid[])
         WHERE (c.restrict_branch IS NULL OR c.restrict_branch = p_branch)
           AND (c.restrict_department IS NULL OR c.restrict_department = p_department)
           AND CASE c.scope
                   WHEN 'company'    THEN true
                   WHEN 'branch'     THEN c.home_branch IS NOT NULL AND p_branch = c.home_branch
                   WHEN 'department' THEN c.home_department IS NOT NULL AND p_department = c.home_department
                   ELSE p_owner IS NOT NULL AND p_owner = ANY (c.users)
               END
    )
$$;

-- ---------------------------------------------------------------------------
-- provision_company: one transaction creates the company, its headquarters
-- branch, the caller's owner membership and the system roles. Runs as the
-- table owner because no company context exists yet; it only ever acts for
-- app_current_user().
-- ---------------------------------------------------------------------------
CREATE FUNCTION provision_company(p_name text, p_slug text, p_legal_name text, p_timezone text,
                                  p_currency text, p_locale text, p_hq_name text)
RETURNS uuid
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    v_user    uuid := app_current_user();
    v_company uuid := gen_random_uuid();
    v_branch  uuid := gen_random_uuid();
BEGIN
    IF v_user IS NULL OR NOT EXISTS (
        SELECT 1 FROM users WHERE id = v_user AND status = 'active' AND deleted_at IS NULL
    ) THEN
        RAISE EXCEPTION 'no active user in context' USING ERRCODE = '42501';
    END IF;

    INSERT INTO companies (id, name, legal_name, slug, timezone, currency, locale, created_by)
    VALUES (v_company, p_name, p_legal_name, p_slug, p_timezone, p_currency, p_locale, v_user);

    INSERT INTO branches (id, company_id, name, code, is_headquarters)
    VALUES (v_branch, v_company, p_hq_name, 'HQ', true);

    INSERT INTO company_memberships (company_id, user_id, status, is_owner, branch_id, joined_on)
    VALUES (v_company, v_user, 'active', true, v_branch, current_date);

    INSERT INTO roles (company_id, name, description, template_key, is_system)
    SELECT v_company, t.name, t.description, t.key, true FROM role_templates t ORDER BY t.sort_order;

    INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
    SELECT v_company, r.id, tp.permission_key, tp.scope
      FROM roles r JOIN role_template_permissions tp ON tp.template_key = r.template_key
     WHERE r.company_id = v_company;

    RETURN v_company;
END
$$;

-- ---------------------------------------------------------------------------
-- Invitation preview / acceptance. Holding the token is the authorisation
-- to see the invitation; accepting additionally requires being signed in
-- with the invited address.
-- ---------------------------------------------------------------------------
CREATE FUNCTION invitation_preview(p_hash bytea)
RETURNS TABLE (company_name text, company_logo_url text, email text, inviter_name text,
               status text, expires_at timestamptz)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    SELECT c.name, c.logo_url, i.email, u.full_name, i.status, i.expires_at
      FROM company_invitations i
      JOIN companies c ON c.id = i.company_id AND c.status = 'active' AND c.deleted_at IS NULL
      LEFT JOIN users u ON u.id = i.invited_by
     WHERE i.token_hash = p_hash
$$;

CREATE FUNCTION accept_invitation(p_hash bytea)
RETURNS uuid
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    v_user       uuid := app_current_user();
    v_email      text;
    v_inv        company_invitations%ROWTYPE;
    v_membership uuid;
    v_status     text;
BEGIN
    SELECT email INTO v_email FROM users WHERE id = v_user AND status = 'active' AND deleted_at IS NULL;
    IF v_email IS NULL THEN
        RAISE EXCEPTION 'no active user in context' USING ERRCODE = '42501';
    END IF;

    SELECT * INTO v_inv FROM company_invitations WHERE token_hash = p_hash FOR UPDATE;
    IF NOT FOUND OR v_inv.status <> 'pending'
       OR NOT EXISTS (SELECT 1 FROM companies WHERE id = v_inv.company_id AND status = 'active' AND deleted_at IS NULL) THEN
        RAISE EXCEPTION 'invitation_invalid' USING ERRCODE = 'P0001';
    END IF;
    IF v_inv.expires_at <= now() THEN
        RAISE EXCEPTION 'invitation_expired' USING ERRCODE = 'P0001';
    END IF;
    IF v_inv.email <> v_email THEN
        RAISE EXCEPTION 'invitation_email_mismatch' USING ERRCODE = 'P0001';
    END IF;

    SELECT id, status INTO v_membership, v_status
      FROM company_memberships WHERE company_id = v_inv.company_id AND user_id = v_user FOR UPDATE;
    IF v_status = 'active' THEN
        RAISE EXCEPTION 'already_member' USING ERRCODE = 'P0001';
    ELSIF v_membership IS NULL THEN
        v_membership := gen_random_uuid();
        INSERT INTO company_memberships (id, company_id, user_id, status, branch_id, department_id, job_title, joined_on)
        VALUES (v_membership, v_inv.company_id, v_user, 'active', v_inv.branch_id, v_inv.department_id,
                v_inv.job_title, current_date);
    ELSE
        UPDATE company_memberships
           SET status = 'active', branch_id = v_inv.branch_id, department_id = v_inv.department_id,
               job_title = coalesce(v_inv.job_title, job_title), left_on = NULL, joined_on = current_date
         WHERE id = v_membership;
    END IF;

    IF v_inv.role_id IS NOT NULL THEN
        INSERT INTO membership_roles (company_id, membership_id, role_id)
        VALUES (v_inv.company_id, v_membership, v_inv.role_id)
        ON CONFLICT DO NOTHING;
    END IF;

    UPDATE company_invitations SET status = 'accepted', accepted_at = now(), accepted_by = v_user WHERE id = v_inv.id;

    INSERT INTO audit_logs (company_id, actor_user_id, actor_type, action, resource_type, resource_id, changes)
    VALUES (v_inv.company_id, v_user, 'user', 'company.invitation.accepted', 'membership', v_membership,
            jsonb_build_object('invitation_id', v_inv.id, 'email', v_inv.email));

    RETURN v_inv.company_id;
END
$$;

-- ---------------------------------------------------------------------------
-- Owner overview: headline numbers for every company the caller owns.
-- ---------------------------------------------------------------------------
CREATE FUNCTION owner_overview()
RETURNS TABLE (company_id uuid, name text, slug text, logo_url text, brand_color text, created_at timestamptz,
               members bigint, branches bigint, departments bigint, pending_invitations bigint)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    SELECT c.id, c.name, c.slug, c.logo_url, c.brand_color, c.created_at,
           (SELECT count(*) FROM company_memberships x WHERE x.company_id = c.id AND x.status = 'active'),
           (SELECT count(*) FROM branches b WHERE b.company_id = c.id AND b.deleted_at IS NULL),
           (SELECT count(*) FROM departments d WHERE d.company_id = c.id AND d.deleted_at IS NULL),
           (SELECT count(*) FROM company_invitations i
             WHERE i.company_id = c.id AND i.status = 'pending' AND i.expires_at > now())
      FROM companies c
      JOIN company_memberships m ON m.company_id = c.id
     WHERE m.user_id = app_current_user() AND m.is_owner AND m.status = 'active'
       AND c.status = 'active' AND c.deleted_at IS NULL
     ORDER BY c.name
$$;

REVOKE ALL ON FUNCTION provision_company(text, text, text, text, text, text, text), invitation_preview(bytea),
                       accept_invitation(bytea), owner_overview() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION provision_company(text, text, text, text, text, text, text), invitation_preview(bytea),
                          accept_invitation(bytea), owner_overview() TO crm_app;
