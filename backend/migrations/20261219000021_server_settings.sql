-- Server settings an administrator can change from the app (email, Google
-- sign-in, the AI key), instead of only through environment variables.
--
-- Values are AES-256-GCM sealed by the API (DATA_ENCRYPTION_KEY, `key_id`
-- as everywhere else); the database never sees them in the clear. Only
-- platform administrators may read or change rows directly; the API itself
-- reads the ciphertext through `server_settings_read()` when it needs a value
-- with nobody signed in (sending a reminder, starting Google sign-in).

CREATE TABLE server_settings (
    id          uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    name        text        NOT NULL UNIQUE CHECK (name IN (
                    'smtp_url', 'mail_from', 'google_client_id', 'google_client_secret', 'anthropic_api_key')),
    value_enc   bytea       NOT NULL,
    key_id      text,
    updated_by  uuid        REFERENCES users (id) ON DELETE SET NULL,
    updated_at  timestamptz NOT NULL DEFAULT now()
);

CREATE FUNCTION app_is_platform_admin() RETURNS boolean
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    SELECT coalesce(
        (SELECT u.is_platform_admin FROM users u
          WHERE u.id = app_current_user() AND u.deleted_at IS NULL AND u.status = 'active'),
        false)
$$;

ALTER TABLE server_settings ENABLE ROW LEVEL SECURITY;
CREATE POLICY platform_admins ON server_settings FOR ALL TO crm_app
    USING (app_is_platform_admin()) WITH CHECK (app_is_platform_admin());
GRANT SELECT, INSERT, UPDATE, DELETE ON server_settings TO crm_app;

CREATE FUNCTION server_settings_read()
RETURNS TABLE (name text, value_enc bytea, key_id text)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp
AS $$ SELECT s.name, s.value_enc, s.key_id FROM server_settings s $$;

-- The first platform administrator: while there is none, the oldest active
-- account becomes one when it signs in. On a new installation that is the
-- person who created the first account; on an existing one, its original
-- owner. Later administrators are made with `crm-api make-admin <email>`.
CREATE FUNCTION auth_claim_first_admin(p_user uuid) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp
AS $$
DECLARE
    v_oldest uuid;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtext('auth_claim_first_admin'));
    IF EXISTS (SELECT 1 FROM users WHERE is_platform_admin AND deleted_at IS NULL) THEN
        RETURN false;
    END IF;
    SELECT id INTO v_oldest FROM users
     WHERE deleted_at IS NULL AND status = 'active'
     ORDER BY created_at, id LIMIT 1;
    IF v_oldest IS DISTINCT FROM p_user THEN
        RETURN false;
    END IF;
    UPDATE users SET is_platform_admin = true WHERE id = p_user;
    RETURN true;
END
$$;

REVOKE ALL ON FUNCTION app_is_platform_admin(), server_settings_read(), auth_claim_first_admin(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION app_is_platform_admin(), server_settings_read(), auth_claim_first_admin(uuid) TO crm_app;
