-- =============================================================================
-- Phase 4: employees & permissions — HR permission catalog, employee
-- profiles, encrypted compensation, shifts, holidays, attendance and leave.
-- =============================================================================

-- ---------------------------------------------------------------------------
-- Permission catalog (must match backend/src/authz/catalog.rs)
-- ---------------------------------------------------------------------------
INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('hr.employees.view',   'hr', 'employees',  'view',      'View employee profiles and emergency contacts', false),
    ('hr.employees.edit',   'hr', 'employees',  'edit',      'Edit employee profiles, employment type and shift', false),
    ('hr.salary.view',      'hr', 'salary',     'view',      'See salaries and compensation history',      true),
    ('hr.salary.edit',      'hr', 'salary',     'edit',      'Record salary changes',                      true),
    ('hr.attendance.view',  'hr', 'attendance', 'view',      'View attendance records',                    false),
    ('hr.attendance.edit',  'hr', 'attendance', 'edit',      'Correct attendance records',                 true),
    ('hr.leave.view',       'hr', 'leave',      'view',      'View leave requests and balances',           false),
    ('hr.leave.approve',    'hr', 'leave',      'approve',   'Approve or reject leave requests',           false),
    ('hr.leave.configure',  'hr', 'leave',      'configure', 'Configure leave types and allowances',       true),
    ('hr.holidays.manage',  'hr', 'holidays',   'manage',    'Manage the holiday calendar',                false),
    ('hr.shifts.manage',    'hr', 'shifts',     'manage',    'Manage work shifts',                         false);

INSERT INTO role_template_permissions (template_key, permission_key, scope)
SELECT 'admin', key, 'company' FROM permissions WHERE module = 'hr';

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('manager', 'hr.employees.view',  'team'),
    ('manager', 'hr.attendance.view', 'team'),
    ('manager', 'hr.leave.view',      'team'),
    ('manager', 'hr.leave.approve',   'team');

-- Backfill system roles of companies that already exist.
INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'hr.%'
ON CONFLICT DO NOTHING;

-- ---------------------------------------------------------------------------
-- Local time of a company (falls back to UTC if the zone is unknown).
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_local_now(tz text) RETURNS timestamp
LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN now() AT TIME ZONE tz;
EXCEPTION WHEN invalid_parameter_value THEN
    RETURN now() AT TIME ZONE 'UTC';
END $$;

-- ---------------------------------------------------------------------------
-- Shifts
-- ---------------------------------------------------------------------------
CREATE TABLE shifts (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name            text        NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    start_time      time        NOT NULL,
    end_time        time        NOT NULL,
    grace_minutes   integer     NOT NULL DEFAULT 10 CHECK (grace_minutes BETWEEN 0 AND 240),
    -- Days off, 0 = Sunday … 6 = Saturday.
    weekly_off      smallint[]  NOT NULL DEFAULT '{0}' CHECK (weekly_off <@ '{0,1,2,3,4,5,6}'::smallint[]),
    is_default      boolean     NOT NULL DEFAULT false,
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    UNIQUE (company_id, name)
);
CREATE UNIQUE INDEX shifts_one_default_uq ON shifts (company_id) WHERE is_default;
CREATE TRIGGER shifts_touch BEFORE UPDATE ON shifts FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Employee profiles (1:1 with a membership)
-- ---------------------------------------------------------------------------
CREATE TABLE employee_profiles (
    membership_id       uuid PRIMARY KEY,
    company_id          uuid        NOT NULL,
    date_of_birth       date,
    gender              text        CHECK (gender IN ('female', 'male', 'other', 'undisclosed')),
    phone               text        CHECK (phone IS NULL OR length(phone) <= 32),
    personal_email      text        CHECK (personal_email IS NULL OR length(personal_email) <= 254),
    address             jsonb       NOT NULL DEFAULT '{}'::jsonb,
    -- [{name, relationship, phone}]
    emergency_contacts  jsonb       NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(emergency_contacts) = 'array'),
    employment_type     text        NOT NULL DEFAULT 'full_time'
                        CHECK (employment_type IN ('full_time', 'part_time', 'contract', 'intern')),
    probation_ends_on   date,
    shift_id            uuid,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    version             integer     NOT NULL DEFAULT 1,
    FOREIGN KEY (company_id, membership_id) REFERENCES company_memberships (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, shift_id) REFERENCES shifts (company_id, id)
);
CREATE INDEX employee_profiles_shift_idx ON employee_profiles (company_id, shift_id);
CREATE TRIGGER employee_profiles_touch BEFORE UPDATE ON employee_profiles FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Compensation history. The amount and its details are AES-256-GCM encrypted
-- by the API (key id kept for rotation); the database never sees plaintext.
-- ---------------------------------------------------------------------------
CREATE TABLE employee_compensation (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid        NOT NULL,
    membership_id   uuid        NOT NULL,
    effective_from  date        NOT NULL,
    ciphertext      bytea       NOT NULL,
    key_id          text        NOT NULL,
    recorded_by     uuid        REFERENCES users (id),
    created_at      timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (company_id, membership_id) REFERENCES company_memberships (company_id, id) ON DELETE CASCADE
);
CREATE INDEX employee_compensation_member_idx ON employee_compensation (company_id, membership_id, effective_from DESC);

-- ---------------------------------------------------------------------------
-- Holidays (company-wide when branch_id is NULL)
-- ---------------------------------------------------------------------------
CREATE TABLE holidays (
    id           uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id   uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    branch_id    uuid,
    on_date      date        NOT NULL,
    name         text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    is_optional  boolean     NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX holidays_uq ON holidays (company_id, on_date, coalesce(branch_id, '00000000-0000-0000-0000-000000000000'::uuid));

-- ---------------------------------------------------------------------------
-- Attendance: one record per person per (company-local) day.
-- ---------------------------------------------------------------------------
CREATE TABLE attendance_records (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid        NOT NULL,
    membership_id   uuid        NOT NULL,
    work_date       date        NOT NULL,
    check_in        timestamptz,
    check_out       timestamptz,
    is_late         boolean     NOT NULL DEFAULT false,
    source          text        NOT NULL DEFAULT 'self' CHECK (source IN ('self', 'manual')),
    note            text        CHECK (note IS NULL OR length(note) <= 500),
    edited_by       uuid        REFERENCES users (id),
    created_at      timestamptz NOT NULL DEFAULT now(),
    updated_at      timestamptz NOT NULL DEFAULT now(),
    version         integer     NOT NULL DEFAULT 1,
    UNIQUE (membership_id, work_date),
    FOREIGN KEY (company_id, membership_id) REFERENCES company_memberships (company_id, id) ON DELETE CASCADE,
    CHECK (check_out IS NULL OR (check_in IS NOT NULL AND check_out >= check_in))
);
CREATE INDEX attendance_company_date_idx ON attendance_records (company_id, work_date);
CREATE TRIGGER attendance_touch BEFORE UPDATE ON attendance_records FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Leave
-- ---------------------------------------------------------------------------
CREATE TABLE leave_types (
    id                 uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id         uuid         NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name               text         NOT NULL CHECK (length(name) BETWEEN 1 AND 100),
    code               text         NOT NULL CHECK (code ~ '^[A-Z0-9_-]{1,16}$'),
    -- Days per calendar year; NULL = no limit.
    annual_allowance   numeric(5,1) CHECK (annual_allowance IS NULL OR annual_allowance BETWEEN 0 AND 366),
    is_paid            boolean      NOT NULL DEFAULT true,
    color              text         NOT NULL DEFAULT '#0F6E5F' CHECK (color ~ '^#[0-9A-Fa-f]{6}$'),
    is_active          boolean      NOT NULL DEFAULT true,
    created_at         timestamptz  NOT NULL DEFAULT now(),
    updated_at         timestamptz  NOT NULL DEFAULT now(),
    version            integer      NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    UNIQUE (company_id, code)
);
CREATE TRIGGER leave_types_touch BEFORE UPDATE ON leave_types FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE leave_requests (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid         NOT NULL,
    membership_id   uuid         NOT NULL,
    leave_type_id   uuid         NOT NULL,
    start_date      date         NOT NULL,
    end_date        date         NOT NULL,
    half_day        boolean      NOT NULL DEFAULT false,
    days            numeric(5,1) NOT NULL CHECK (days > 0),
    reason          text         CHECK (reason IS NULL OR length(reason) <= 1000),
    status          text         NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected', 'cancelled')),
    decided_by      uuid         REFERENCES users (id),
    decided_at      timestamptz,
    decision_note   text         CHECK (decision_note IS NULL OR length(decision_note) <= 1000),
    created_at      timestamptz  NOT NULL DEFAULT now(),
    updated_at      timestamptz  NOT NULL DEFAULT now(),
    version         integer      NOT NULL DEFAULT 1,
    FOREIGN KEY (company_id, membership_id) REFERENCES company_memberships (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, leave_type_id) REFERENCES leave_types (company_id, id),
    CHECK (end_date >= start_date),
    CHECK (NOT half_day OR start_date = end_date)
);
CREATE INDEX leave_requests_member_idx ON leave_requests (company_id, membership_id, start_date);
CREATE INDEX leave_requests_pending_idx ON leave_requests (company_id, status) WHERE status = 'pending';
CREATE TRIGGER leave_requests_touch BEFORE UPDATE ON leave_requests FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Row-level security & privileges
-- ---------------------------------------------------------------------------
ALTER TABLE shifts                ENABLE ROW LEVEL SECURITY;
ALTER TABLE employee_profiles     ENABLE ROW LEVEL SECURITY;
ALTER TABLE employee_compensation ENABLE ROW LEVEL SECURITY;
ALTER TABLE holidays              ENABLE ROW LEVEL SECURITY;
ALTER TABLE attendance_records    ENABLE ROW LEVEL SECURITY;
ALTER TABLE leave_types           ENABLE ROW LEVEL SECURITY;
ALTER TABLE leave_requests        ENABLE ROW LEVEL SECURITY;

CREATE POLICY tenant_isolation ON shifts FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON employee_profiles FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON holidays FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON attendance_records FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON leave_types FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON leave_requests FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
-- Compensation history is append-only for the runtime role.
CREATE POLICY tenant_read ON employee_compensation FOR SELECT TO crm_app
    USING (company_id = app_current_company());
CREATE POLICY tenant_append ON employee_compensation FOR INSERT TO crm_app
    WITH CHECK (company_id = app_current_company());

GRANT SELECT, INSERT, UPDATE, DELETE ON shifts, employee_profiles, holidays, attendance_records,
    leave_types, leave_requests TO crm_app;
GRANT SELECT, INSERT ON employee_compensation TO crm_app;
GRANT EXECUTE ON FUNCTION app_local_now(text) TO crm_app;

-- ---------------------------------------------------------------------------
-- Provisioning: new companies also get a default shift and leave types.
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_seed_hr_defaults(p_company uuid, p_shift text, p_casual text, p_sick text, p_unpaid text)
RETURNS void LANGUAGE sql AS $$
    INSERT INTO shifts (company_id, name, start_time, end_time, grace_minutes, weekly_off, is_default)
    VALUES (p_company, p_shift, '09:30', '18:30', 10, '{0}', true)
    ON CONFLICT DO NOTHING;
    INSERT INTO leave_types (company_id, name, code, annual_allowance, is_paid, color) VALUES
        (p_company, p_casual, 'CL',  12,   true,  '#0F6E5F'),
        (p_company, p_sick,   'SL',  7,    true,  '#D9731A'),
        (p_company, p_unpaid, 'LWP', NULL, false, '#64748B')
    ON CONFLICT DO NOTHING;
$$;
GRANT EXECUTE ON FUNCTION app_seed_hr_defaults(uuid, text, text, text, text) TO crm_app;

SELECT app_seed_hr_defaults(id, 'General', 'Casual leave', 'Sick leave', 'Unpaid leave') FROM companies;
