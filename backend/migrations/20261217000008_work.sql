-- =============================================================================
-- Phase 6b: Projects and tasks — projects with members and milestones, tasks
-- (board order, priorities, dates, recurrence, dependencies, checklists,
-- comments) and time tracking with one running timer per person.
-- =============================================================================

-- ---------------------------------------------------------------------------
-- Permission catalog (must match backend/src/authz/catalog.rs)
-- ---------------------------------------------------------------------------
INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('work.projects.view',   'work', 'projects', 'view',   'View projects',                                     false),
    ('work.projects.create', 'work', 'projects', 'create', 'Create projects',                                   false),
    ('work.projects.edit',   'work', 'projects', 'edit',   'Edit projects, members and milestones',             false),
    ('work.projects.delete', 'work', 'projects', 'delete', 'Delete projects',                                   true),
    ('work.tasks.view',      'work', 'tasks',    'view',   'View tasks',                                        false),
    ('work.tasks.create',    'work', 'tasks',    'create', 'Create tasks',                                      false),
    ('work.tasks.edit',      'work', 'tasks',    'edit',   'Edit tasks, move them on the board and log time',   false),
    ('work.tasks.delete',    'work', 'tasks',    'delete', 'Delete tasks',                                      true),
    ('work.tasks.assign',    'work', 'tasks',    'assign', 'Assign tasks to other people',                      false),
    ('work.time.view',       'work', 'time',     'view',   'View time logged by other people',                  false);

INSERT INTO role_template_permissions (template_key, permission_key, scope)
SELECT 'admin', key, 'company' FROM permissions WHERE module = 'work';

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('manager',  'work.projects.view',   'team'),
    ('manager',  'work.projects.create', 'team'),
    ('manager',  'work.projects.edit',   'team'),
    ('manager',  'work.tasks.view',      'team'),
    ('manager',  'work.tasks.create',    'team'),
    ('manager',  'work.tasks.edit',      'team'),
    ('manager',  'work.tasks.assign',    'team'),
    ('manager',  'work.time.view',       'team'),
    ('employee', 'work.projects.view',   'own'),
    ('employee', 'work.tasks.view',      'own'),
    ('employee', 'work.tasks.create',    'own'),
    ('employee', 'work.tasks.edit',      'own');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'work.%'
ON CONFLICT DO NOTHING;

-- ---------------------------------------------------------------------------
-- Projects, members, milestones
-- ---------------------------------------------------------------------------
CREATE TABLE projects (
    id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id       uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    -- Short key that prefixes task numbers (WEB-12).
    code             text        NOT NULL CHECK (code ~ '^[A-Z][A-Z0-9]{1,9}$'),
    name             text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    description      text        CHECK (description IS NULL OR length(description) <= 4000),
    customer_id      uuid,
    status           text        NOT NULL DEFAULT 'active'
                     CHECK (status IN ('planned', 'active', 'on_hold', 'completed', 'cancelled')),
    start_date       date,
    due_date         date,
    color            text        NOT NULL DEFAULT '#0f766e' CHECK (color ~ '^#[0-9a-f]{6}$'),
    next_task_number integer     NOT NULL DEFAULT 1 CHECK (next_task_number > 0),
    owner_user_id    uuid        REFERENCES users (id),
    branch_id        uuid,
    department_id    uuid,
    created_by       uuid        REFERENCES users (id),
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now(),
    version          integer     NOT NULL DEFAULT 1,
    deleted_at       timestamptz,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, customer_id) REFERENCES customers (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id),
    CHECK (due_date IS NULL OR start_date IS NULL OR due_date >= start_date)
);
CREATE UNIQUE INDEX projects_code_uq ON projects (company_id, code) WHERE deleted_at IS NULL;
CREATE INDEX projects_owner_idx ON projects (company_id, owner_user_id) WHERE deleted_at IS NULL;
-- next_task_number changes on every new task and must not cause edit conflicts.
CREATE FUNCTION app_touch_project_row() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (to_jsonb(NEW) - 'next_task_number' - 'updated_at' - 'version')
       IS DISTINCT FROM (to_jsonb(OLD) - 'next_task_number' - 'updated_at' - 'version') THEN
        NEW.updated_at := now();
        NEW.version := OLD.version + 1;
    ELSE
        NEW.updated_at := OLD.updated_at;
        NEW.version := OLD.version;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER projects_touch BEFORE UPDATE ON projects FOR EACH ROW EXECUTE FUNCTION app_touch_project_row();

-- People who work on a project can see it and its tasks whatever their scope.
CREATE TABLE project_members (
    company_id uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    project_id uuid        NOT NULL,
    user_id    uuid        NOT NULL REFERENCES users (id),
    added_by   uuid        REFERENCES users (id),
    added_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, user_id),
    FOREIGN KEY (company_id, project_id) REFERENCES projects (company_id, id) ON DELETE CASCADE
);
CREATE INDEX project_members_user_idx ON project_members (company_id, user_id);

CREATE TABLE milestones (
    id           uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id   uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    project_id   uuid        NOT NULL,
    name         text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    due_date     date        NOT NULL,
    completed_at timestamptz,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    UNIQUE (company_id, project_id, id),
    FOREIGN KEY (company_id, project_id) REFERENCES projects (company_id, id) ON DELETE CASCADE
);
CREATE INDEX milestones_project_idx ON milestones (project_id, due_date);
CREATE TRIGGER milestones_touch BEFORE UPDATE ON milestones FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Tasks
-- ---------------------------------------------------------------------------
CREATE TABLE tasks (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id           uuid             NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    project_id           uuid,
    -- Per-project sequence (WEB-12); personal tasks have none.
    number               integer,
    milestone_id         uuid,
    title                text             NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    description          text             CHECK (description IS NULL OR length(description) <= 8000),
    status               text             NOT NULL DEFAULT 'todo'
                         CHECK (status IN ('todo', 'in_progress', 'review', 'done')),
    priority             text             NOT NULL DEFAULT 'medium'
                         CHECK (priority IN ('low', 'medium', 'high', 'urgent')),
    start_date           date,
    due_date             date,
    estimate_minutes     integer          CHECK (estimate_minutes IS NULL OR estimate_minutes BETWEEN 1 AND 100000),
    -- Order of cards within a status column (ascending).
    position             double precision NOT NULL DEFAULT 0,
    completed_at         timestamptz,
    -- {"freq": "daily|weekly|monthly", "interval": 1..365, "until": "YYYY-MM-DD"?}
    recurrence           jsonb,
    -- The task this one was repeated from.
    recurrence_parent_id uuid,
    assignee_user_id     uuid             REFERENCES users (id),
    branch_id            uuid,
    department_id        uuid,
    created_by           uuid             REFERENCES users (id),
    created_at           timestamptz      NOT NULL DEFAULT now(),
    updated_at           timestamptz      NOT NULL DEFAULT now(),
    version              integer          NOT NULL DEFAULT 1,
    deleted_at           timestamptz,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, project_id) REFERENCES projects (company_id, id),
    FOREIGN KEY (company_id, project_id, milestone_id) REFERENCES milestones (company_id, project_id, id),
    FOREIGN KEY (company_id, recurrence_parent_id) REFERENCES tasks (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id),
    CHECK ((project_id IS NULL) = (number IS NULL)),
    CHECK (milestone_id IS NULL OR project_id IS NOT NULL),
    CHECK ((status = 'done') = (completed_at IS NOT NULL)),
    CHECK (due_date IS NULL OR start_date IS NULL OR due_date >= start_date),
    CHECK (recurrence IS NULL OR (due_date IS NOT NULL AND recurrence ? 'freq'))
);
CREATE UNIQUE INDEX tasks_number_uq ON tasks (project_id, number);
CREATE INDEX tasks_board_idx ON tasks (company_id, project_id, status, position) WHERE deleted_at IS NULL;
CREATE INDEX tasks_assignee_idx ON tasks (company_id, assignee_user_id, status) WHERE deleted_at IS NULL;
CREATE INDEX tasks_due_idx ON tasks (company_id, due_date) WHERE deleted_at IS NULL AND due_date IS NOT NULL;
CREATE TRIGGER tasks_touch BEFORE UPDATE ON tasks FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE task_dependencies (
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    -- task_id cannot be finished before depends_on_id.
    task_id       uuid        NOT NULL,
    depends_on_id uuid        NOT NULL,
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (task_id, depends_on_id),
    FOREIGN KEY (company_id, task_id) REFERENCES tasks (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, depends_on_id) REFERENCES tasks (company_id, id) ON DELETE CASCADE,
    CHECK (task_id <> depends_on_id)
);
CREATE INDEX task_dependencies_reverse_idx ON task_dependencies (depends_on_id);

CREATE TABLE task_checklist_items (
    id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    task_id    uuid        NOT NULL,
    body       text        NOT NULL CHECK (length(body) BETWEEN 1 AND 300),
    done       boolean     NOT NULL DEFAULT false,
    sort_order integer     NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (company_id, task_id) REFERENCES tasks (company_id, id) ON DELETE CASCADE
);
CREATE INDEX task_checklist_task_idx ON task_checklist_items (task_id, sort_order);

CREATE TABLE task_comments (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id     uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    task_id        uuid        NOT NULL,
    author_user_id uuid        NOT NULL REFERENCES users (id),
    body           text        NOT NULL CHECK (length(body) BETWEEN 1 AND 4000),
    created_at     timestamptz NOT NULL DEFAULT now(),
    edited_at      timestamptz,
    FOREIGN KEY (company_id, task_id) REFERENCES tasks (company_id, id) ON DELETE CASCADE
);
CREATE INDEX task_comments_task_idx ON task_comments (task_id, created_at);

-- ---------------------------------------------------------------------------
-- Time tracking
-- ---------------------------------------------------------------------------
CREATE TABLE time_entries (
    id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    task_id    uuid        NOT NULL,
    user_id    uuid        NOT NULL REFERENCES users (id),
    started_at timestamptz NOT NULL,
    -- NULL while the timer runs.
    ended_at   timestamptz,
    minutes    integer     CHECK (minutes IS NULL OR minutes BETWEEN 0 AND 1440),
    note       text        CHECK (note IS NULL OR length(note) <= 500),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    version    integer     NOT NULL DEFAULT 1,
    FOREIGN KEY (company_id, task_id) REFERENCES tasks (company_id, id) ON DELETE CASCADE,
    CHECK ((ended_at IS NULL) = (minutes IS NULL)),
    CHECK (ended_at IS NULL OR ended_at >= started_at)
);
CREATE UNIQUE INDEX time_entries_running_uq ON time_entries (company_id, user_id) WHERE ended_at IS NULL;
CREATE INDEX time_entries_user_idx ON time_entries (company_id, user_id, started_at DESC);
CREATE INDEX time_entries_task_idx ON time_entries (task_id);
CREATE TRIGGER time_entries_touch BEFORE UPDATE ON time_entries FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Row-level security
-- ---------------------------------------------------------------------------
ALTER TABLE projects             ENABLE ROW LEVEL SECURITY;
ALTER TABLE project_members      ENABLE ROW LEVEL SECURITY;
ALTER TABLE milestones           ENABLE ROW LEVEL SECURITY;
ALTER TABLE tasks                ENABLE ROW LEVEL SECURITY;
ALTER TABLE task_dependencies    ENABLE ROW LEVEL SECURITY;
ALTER TABLE task_checklist_items ENABLE ROW LEVEL SECURITY;
ALTER TABLE task_comments        ENABLE ROW LEVEL SECURITY;
ALTER TABLE time_entries         ENABLE ROW LEVEL SECURITY;

CREATE POLICY tenant_isolation ON projects FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON project_members FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON milestones FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON tasks FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON task_dependencies FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON task_checklist_items FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON task_comments FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON time_entries FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());

GRANT SELECT, INSERT, UPDATE, DELETE ON projects, project_members, milestones, tasks, task_dependencies,
    task_checklist_items, task_comments, time_entries TO crm_app;
