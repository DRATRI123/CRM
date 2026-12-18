-- =============================================================================
-- Phase 11a: documents and notifications.
--
-- Documents: files with versions, kept in object storage (S3-compatible, or
-- a directory for single-server installs). A document either belongs to the
-- company library or is attached to one record (lead, customer, opportunity,
-- project, or an employee). Attached documents are visible to whoever may see
-- the record; library documents follow `documents.files.*` scopes.
--
-- Notifications: one row per person and event. Everyone reads only their
-- own; anyone in the company may create one for a colleague, but only
-- through `app_notify`, which honours the recipient's (private) preferences.
-- Email copies leave through an outbox drained by the worker.
-- =============================================================================

INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('documents.files.view',   'documents', 'files', 'view',   'View documents in the company library', false),
    ('documents.files.create', 'documents', 'files', 'create', 'Upload documents and new versions', false),
    ('documents.files.edit',   'documents', 'files', 'edit',   'Rename documents and change their category or expiry', false),
    ('documents.files.delete', 'documents', 'files', 'delete', 'Delete documents', false);

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('admin',    'documents.files.view',   'company'),
    ('admin',    'documents.files.create', 'company'),
    ('admin',    'documents.files.edit',   'company'),
    ('admin',    'documents.files.delete', 'company'),
    ('manager',  'documents.files.view',   'company'),
    ('manager',  'documents.files.create', 'company'),
    ('manager',  'documents.files.edit',   'branch'),
    ('manager',  'documents.files.delete', 'own'),
    ('employee', 'documents.files.view',   'company'),
    ('employee', 'documents.files.create', 'own'),
    ('employee', 'documents.files.edit',   'own'),
    ('employee', 'documents.files.delete', 'own');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'documents.%'
ON CONFLICT DO NOTHING;

-- -----------------------------------------------------------------------------
-- Documents
-- -----------------------------------------------------------------------------

CREATE TABLE documents (
    company_id        uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    id                uuid        NOT NULL,
    title             text        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    description       text        CHECK (char_length(description) <= 2000),
    category          text        CHECK (char_length(category) BETWEEN 1 AND 60),
    -- NULL: company library. Otherwise the record it is attached to.
    record_type       text        CHECK (record_type IN ('lead', 'customer', 'opportunity', 'project', 'employee')),
    record_id         uuid,
    -- Uploader, and where the document sits for scope checks (copied from the
    -- record, or the uploader's branch and department for library documents).
    owner_user_id     uuid        NOT NULL REFERENCES users (id),
    branch_id         uuid,
    department_id     uuid,
    expires_on        date,
    -- Last reminder stage sent for the current expiry date (30, 7, 0 days).
    reminded_stage    smallint    CHECK (reminded_stage IN (30, 7, 0)),
    current_version   integer     NOT NULL DEFAULT 0 CHECK (current_version >= 0),
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    deleted_at        timestamptz,
    PRIMARY KEY (company_id, id),
    CHECK ((record_type IS NULL) = (record_id IS NULL))
);
CREATE INDEX documents_record ON documents (company_id, record_type, record_id) WHERE deleted_at IS NULL;
CREATE INDEX documents_library ON documents (company_id, updated_at DESC) WHERE deleted_at IS NULL AND record_type IS NULL;
CREATE INDEX documents_expiry ON documents (expires_on) WHERE deleted_at IS NULL AND expires_on IS NOT NULL;

CREATE TABLE document_versions (
    company_id     uuid        NOT NULL,
    id             uuid        NOT NULL,
    document_id    uuid        NOT NULL,
    version        integer     NOT NULL CHECK (version >= 1),
    file_name      text        NOT NULL CHECK (char_length(file_name) BETWEEN 1 AND 200),
    content_type   text        NOT NULL CHECK (char_length(content_type) <= 120),
    size_bytes     bigint      NOT NULL CHECK (size_bytes > 0),
    sha256         text        NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    -- Object key in storage; never derived from user input.
    storage_key    text        NOT NULL,
    note           text        CHECK (char_length(note) <= 500),
    uploaded_by    uuid        NOT NULL REFERENCES users (id),
    created_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (company_id, id),
    UNIQUE (company_id, document_id, version),
    FOREIGN KEY (company_id, document_id) REFERENCES documents (company_id, id) ON DELETE CASCADE
);

-- Objects of deleted documents, removed from storage by the worker.
CREATE TABLE storage_trash (
    storage_key  text        PRIMARY KEY,
    company_id   uuid        NOT NULL,
    queued_at    timestamptz NOT NULL DEFAULT now()
);

ALTER TABLE documents         ENABLE ROW LEVEL SECURITY;
ALTER TABLE document_versions ENABLE ROW LEVEL SECURITY;
ALTER TABLE storage_trash     ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_isolation ON documents FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON document_versions FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
-- The API only queues objects for removal; the worker reads the queue through
-- app_claim_storage_trash.
CREATE POLICY queue_only ON storage_trash FOR INSERT TO crm_app WITH CHECK (company_id = app_current_company());
GRANT SELECT, INSERT, UPDATE, DELETE ON documents TO crm_app;
GRANT SELECT, INSERT, DELETE ON document_versions TO crm_app;
GRANT INSERT ON storage_trash TO crm_app;

CREATE FUNCTION app_claim_storage_trash(p_limit integer)
RETURNS TABLE (storage_key text)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    DELETE FROM storage_trash t
     WHERE t.storage_key IN (SELECT s.storage_key FROM storage_trash s ORDER BY s.queued_at
                              LIMIT greatest(1, least(p_limit, 500)) FOR UPDATE SKIP LOCKED)
    RETURNING t.storage_key;
$$;
REVOKE ALL ON FUNCTION app_claim_storage_trash(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_claim_storage_trash(integer) TO crm_app;

-- -----------------------------------------------------------------------------
-- Notifications
-- -----------------------------------------------------------------------------

CREATE TABLE notifications (
    company_id    uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    id            uuid        NOT NULL DEFAULT gen_random_uuid(),
    user_id       uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind          text        NOT NULL CHECK (kind ~ '^[a-z_]+\.[a-z_]+$'),
    title         text        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    body          text        CHECK (char_length(body) <= 1000),
    -- In-app path such as /tasks/view?id=…; never an external URL.
    link          text        CHECK (link ~ '^/[A-Za-z0-9/_?=&.%-]*$' AND char_length(link) <= 300),
    actor_user_id uuid        REFERENCES users (id) ON DELETE SET NULL,
    read_at       timestamptz,
    -- Email copy: 'none' (not wanted), 'pending', 'sent', 'failed'.
    email_status  text        NOT NULL DEFAULT 'none' CHECK (email_status IN ('none', 'pending', 'sent', 'failed')),
    created_at    timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (company_id, id)
);
CREATE INDEX notifications_inbox ON notifications (company_id, user_id, created_at DESC);
CREATE INDEX notifications_unread ON notifications (company_id, user_id) WHERE read_at IS NULL;
CREATE INDEX notifications_outbox ON notifications (created_at) WHERE email_status = 'pending';

CREATE TABLE notification_preferences (
    company_id  uuid    NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    user_id     uuid    NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind        text    NOT NULL CHECK (kind ~ '^[a-z_]+\.[a-z_]+$'),
    in_app      boolean NOT NULL DEFAULT true,
    email       boolean NOT NULL DEFAULT true,
    PRIMARY KEY (company_id, user_id, kind)
);

ALTER TABLE notifications            ENABLE ROW LEVEL SECURITY;
ALTER TABLE notification_preferences ENABLE ROW LEVEL SECURITY;
CREATE POLICY own_notifications ON notifications FOR SELECT TO crm_app
    USING (company_id = app_current_company() AND user_id = app_current_user());
CREATE POLICY own_notifications_update ON notifications FOR UPDATE TO crm_app
    USING (company_id = app_current_company() AND user_id = app_current_user())
    WITH CHECK (company_id = app_current_company() AND user_id = app_current_user());
CREATE POLICY own_notifications_delete ON notifications FOR DELETE TO crm_app
    USING (company_id = app_current_company() AND user_id = app_current_user());
CREATE POLICY own_preferences ON notification_preferences FOR ALL TO crm_app
    USING (company_id = app_current_company() AND user_id = app_current_user())
    WITH CHECK (company_id = app_current_company() AND user_id = app_current_user());
GRANT SELECT, DELETE ON notifications TO crm_app;
GRANT UPDATE (read_at) ON notifications TO crm_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON notification_preferences TO crm_app;

-- Notify an active member of the current company. Reads the recipient's
-- preferences (private to them) and returns the new id, or NULL when they
-- switched this kind off entirely.
CREATE FUNCTION app_notify(p_user uuid, p_kind text, p_title text, p_body text, p_link text, p_email_default boolean)
RETURNS uuid
LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    v_company uuid := app_current_company();
    v_in_app boolean;
    v_email boolean;
    v_id uuid;
BEGIN
    IF v_company IS NULL THEN
        RAISE EXCEPTION 'app_notify needs a company context';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM company_memberships m
                    WHERE m.company_id = v_company AND m.user_id = p_user AND m.status = 'active') THEN
        RETURN NULL;
    END IF;
    SELECT p.in_app, p.email INTO v_in_app, v_email
      FROM notification_preferences p
     WHERE p.company_id = v_company AND p.user_id = p_user AND p.kind = p_kind;
    v_in_app := coalesce(v_in_app, true);
    v_email := coalesce(v_email, p_email_default);
    IF NOT v_in_app AND NOT v_email THEN
        RETURN NULL;
    END IF;
    INSERT INTO notifications (company_id, user_id, kind, title, body, link, actor_user_id, read_at, email_status)
    VALUES (v_company, p_user, p_kind, left(p_title, 200), left(p_body, 1000), p_link,
            app_current_user(),
            -- Email-only: nothing to read in the app.
            CASE WHEN v_in_app THEN NULL ELSE now() END,
            CASE WHEN v_email THEN 'pending' ELSE 'none' END)
    RETURNING id INTO v_id;
    RETURN v_id;
END;
$$;
REVOKE ALL ON FUNCTION app_notify(uuid, text, text, text, text, boolean) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_notify(uuid, text, text, text, text, boolean) TO crm_app;

-- Worker: claim pending email copies (with the address) and mark them sent;
-- the worker marks failures back.
CREATE FUNCTION app_claim_notification_emails(p_limit integer)
RETURNS TABLE (id uuid, company_id uuid, email text, company_name text, title text, body text, link text)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    WITH due AS (
        SELECT n.company_id, n.id FROM notifications n
         WHERE n.email_status = 'pending'
         ORDER BY n.created_at
         LIMIT greatest(1, least(p_limit, 200))
         FOR UPDATE SKIP LOCKED
    )
    UPDATE notifications n SET email_status = 'sent'
      FROM due, users u, companies c
     WHERE n.company_id = due.company_id AND n.id = due.id AND u.id = n.user_id AND c.id = n.company_id
    RETURNING n.id, n.company_id, u.email::text, c.name, n.title, n.body, n.link;
$$;
REVOKE ALL ON FUNCTION app_claim_notification_emails(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_claim_notification_emails(integer) TO crm_app;

CREATE FUNCTION app_mark_notification_email_failed(p_company uuid, p_id uuid)
RETURNS void
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    UPDATE notifications SET email_status = 'failed' WHERE company_id = p_company AND id = p_id;
$$;
REVOKE ALL ON FUNCTION app_mark_notification_email_failed(uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_mark_notification_email_failed(uuid, uuid) TO crm_app;

-- Worker: documents that reached a reminder stage (30, 7 and 0 days before
-- expiry, in each company's own time zone) and have not been reminded at that
-- stage. Notifies the uploader and, for employee documents, the employee;
-- returns how many notifications were created.
CREATE FUNCTION app_queue_document_reminders()
RETURNS integer
LANGUAGE plpgsql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    r record;
    v_count integer := 0;
    v_user uuid;
    v_in_app boolean;
    v_email boolean;
BEGIN
    FOR r IN
        SELECT d.company_id, d.id, d.title, d.expires_on, d.owner_user_id, d.record_type, d.record_id,
               CASE WHEN d.expires_on - t.today <= 0 THEN 0 WHEN d.expires_on - t.today <= 7 THEN 7 ELSE 30 END AS stage,
               d.expires_on - t.today AS days_left
          FROM documents d
          JOIN companies c ON c.id = d.company_id
          CROSS JOIN LATERAL (SELECT (now() AT TIME ZONE coalesce(c.timezone, 'UTC'))::date AS today) t
         WHERE d.deleted_at IS NULL AND d.expires_on IS NOT NULL
           AND d.expires_on - t.today <= 30
           AND d.expires_on - t.today >= -1
           AND (d.reminded_stage IS NULL OR d.reminded_stage >
                CASE WHEN d.expires_on - t.today <= 0 THEN 0 WHEN d.expires_on - t.today <= 7 THEN 7 ELSE 30 END)
         ORDER BY d.expires_on
         LIMIT 500
         FOR UPDATE OF d SKIP LOCKED
    LOOP
        UPDATE documents SET reminded_stage = r.stage WHERE company_id = r.company_id AND id = r.id;
        FOR v_user IN
            SELECT DISTINCT u FROM unnest(ARRAY[r.owner_user_id,
                (SELECT m.user_id FROM company_memberships m
                  WHERE r.record_type = 'employee' AND m.company_id = r.company_id AND m.id = r.record_id)]) AS u
             WHERE u IS NOT NULL
        LOOP
            CONTINUE WHEN NOT EXISTS (SELECT 1 FROM company_memberships m
                                       WHERE m.company_id = r.company_id AND m.user_id = v_user AND m.status = 'active');
            SELECT p.in_app, p.email INTO v_in_app, v_email FROM notification_preferences p
             WHERE p.company_id = r.company_id AND p.user_id = v_user AND p.kind = 'document.expiring';
            v_in_app := coalesce(v_in_app, true);
            v_email := coalesce(v_email, true);
            CONTINUE WHEN NOT v_in_app AND NOT v_email;
            INSERT INTO notifications (company_id, user_id, kind, title, body, link, read_at, email_status)
            VALUES (r.company_id, v_user, 'document.expiring',
                    left(CASE WHEN r.days_left < 0 THEN 'Expired: ' WHEN r.days_left = 0 THEN 'Expires today: '
                              ELSE 'Expires in ' || r.days_left || ' days: ' END || r.title, 200),
                    'Expiry date: ' || to_char(r.expires_on, 'YYYY-MM-DD'),
                    '/documents/view?id=' || r.id,
                    CASE WHEN v_in_app THEN NULL ELSE now() END,
                    CASE WHEN v_email THEN 'pending' ELSE 'none' END);
            v_count := v_count + 1;
        END LOOP;
    END LOOP;
    RETURN v_count;
END;
$$;
REVOKE ALL ON FUNCTION app_queue_document_reminders() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_queue_document_reminders() TO crm_app;

-- Old read notifications are removed after 180 days.
CREATE FUNCTION app_prune_notifications()
RETURNS integer
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    WITH gone AS (DELETE FROM notifications
                   WHERE read_at IS NOT NULL AND created_at < now() - interval '180 days'
                     AND email_status <> 'pending' RETURNING 1)
    SELECT count(*)::integer FROM gone;
$$;
REVOKE ALL ON FUNCTION app_prune_notifications() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_prune_notifications() TO crm_app;
