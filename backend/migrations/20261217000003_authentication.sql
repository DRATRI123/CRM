-- =============================================================================
-- Phase 2: authentication, sessions, MFA, password reset, login history.
--
-- Refresh-token model: a `session` is one signed-in device (a token family).
-- Each refresh rotates to a new `refresh_tokens` row; presenting an already
-- used token is treated as theft and revokes the whole session.
-- =============================================================================

ALTER TABLE users
    ADD COLUMN failed_login_count   integer     NOT NULL DEFAULT 0,
    ADD COLUMN locked_until         timestamptz,
    ADD COLUMN password_changed_at  timestamptz,
    ADD COLUMN mfa_enabled          boolean     NOT NULL DEFAULT false;

CREATE TABLE sessions (
    id             uuid PRIMARY KEY,
    user_id        uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    status         text        NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'revoked')),
    user_agent     text,
    ip_address     inet,
    created_at     timestamptz NOT NULL DEFAULT now(),
    last_seen_at   timestamptz NOT NULL DEFAULT now(),
    expires_at     timestamptz NOT NULL,                 -- absolute lifetime of the sign-in
    revoked_at     timestamptz,
    revoke_reason  text
);
CREATE INDEX sessions_user_active_idx ON sessions (user_id) WHERE status = 'active';

CREATE TABLE refresh_tokens (
    id           uuid PRIMARY KEY,
    session_id   uuid        NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    user_id      uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash   bytea       NOT NULL UNIQUE,            -- SHA-256 of the opaque token
    status       text        NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'used', 'revoked')),
    created_at   timestamptz NOT NULL DEFAULT now(),
    used_at      timestamptz,
    expires_at   timestamptz NOT NULL
);
CREATE INDEX refresh_tokens_session_idx ON refresh_tokens (session_id);

CREATE TABLE login_events (
    id              uuid PRIMARY KEY,
    user_id         uuid REFERENCES users (id) ON DELETE CASCADE,   -- NULL when the email is unknown
    email_attempted text        NOT NULL,
    success         boolean     NOT NULL,
    failure_reason  text CHECK (failure_reason IN ('bad_credentials', 'locked', 'disabled', 'mfa_failed', 'rate_limited')),
    ip_address      inet,
    user_agent      text,
    occurred_at     timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX login_events_user_idx ON login_events (user_id, occurred_at DESC);

CREATE TABLE mfa_totp (
    user_id            uuid PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    secret_ciphertext  bytea       NOT NULL,              -- AES-256-GCM: nonce(12) || ciphertext
    key_id             text        NOT NULL,              -- which data key encrypted it (rotation)
    confirmed_at       timestamptz,                       -- NULL until the first valid code
    last_used_step     bigint,                            -- prevents replay of the same code
    created_at         timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE mfa_recovery_codes (
    id         uuid PRIMARY KEY,
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    code_hash  bytea       NOT NULL,
    used_at    timestamptz,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX mfa_recovery_user_idx ON mfa_recovery_codes (user_id) WHERE used_at IS NULL;

CREATE TABLE password_reset_tokens (
    id          uuid PRIMARY KEY,
    user_id     uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash  bytea       NOT NULL UNIQUE,
    expires_at  timestamptz NOT NULL,
    used_at     timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now()
);

-- ---------------------------------------------------------------------------
-- RLS: everything here belongs to exactly one user.
-- ---------------------------------------------------------------------------
ALTER TABLE sessions              ENABLE ROW LEVEL SECURITY;
ALTER TABLE refresh_tokens        ENABLE ROW LEVEL SECURITY;
ALTER TABLE login_events          ENABLE ROW LEVEL SECURITY;
ALTER TABLE mfa_totp              ENABLE ROW LEVEL SECURITY;
ALTER TABLE mfa_recovery_codes    ENABLE ROW LEVEL SECURITY;
ALTER TABLE password_reset_tokens ENABLE ROW LEVEL SECURITY;

CREATE POLICY own_rows ON sessions FOR ALL TO crm_app
    USING (user_id = app_current_user()) WITH CHECK (user_id = app_current_user());
CREATE POLICY own_rows ON refresh_tokens FOR ALL TO crm_app
    USING (user_id = app_current_user()) WITH CHECK (user_id = app_current_user());
CREATE POLICY own_rows ON mfa_totp FOR ALL TO crm_app
    USING (user_id = app_current_user()) WITH CHECK (user_id = app_current_user());
CREATE POLICY own_rows ON mfa_recovery_codes FOR ALL TO crm_app
    USING (user_id = app_current_user()) WITH CHECK (user_id = app_current_user());
CREATE POLICY own_rows ON password_reset_tokens FOR ALL TO crm_app
    USING (user_id = app_current_user()) WITH CHECK (user_id = app_current_user());
CREATE POLICY own_read ON login_events FOR SELECT TO crm_app
    USING (user_id = app_current_user());
CREATE POLICY append ON login_events FOR INSERT TO crm_app
    WITH CHECK (user_id IS NOT DISTINCT FROM app_current_user());

GRANT SELECT, INSERT, UPDATE ON sessions, refresh_tokens, mfa_totp, password_reset_tokens TO crm_app;
GRANT SELECT, INSERT, UPDATE, DELETE ON mfa_recovery_codes TO crm_app;
GRANT DELETE ON mfa_totp TO crm_app;
GRANT SELECT, INSERT ON login_events TO crm_app;

-- ---------------------------------------------------------------------------
-- Narrow SECURITY DEFINER entry points for the moments when the acting user
-- is not yet known (login, registration, refresh, password reset). Each
-- returns only the columns the flow needs.
-- ---------------------------------------------------------------------------
CREATE FUNCTION auth_lookup_user(p_email text)
RETURNS TABLE (id uuid, password_hash text, status text, locked_until timestamptz, mfa_enabled boolean)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    SELECT u.id, u.password_hash, u.status, u.locked_until, u.mfa_enabled
      FROM users u
     WHERE u.email = lower(p_email) AND u.deleted_at IS NULL
$$;

CREATE FUNCTION auth_register_user(p_id uuid, p_email text, p_full_name text, p_password_hash text, p_locale text)
RETURNS uuid
LANGUAGE sql SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    INSERT INTO users (id, email, full_name, password_hash, locale, password_changed_at)
    VALUES (p_id, lower(p_email), p_full_name, p_password_hash, p_locale, now())
    RETURNING id
$$;

CREATE FUNCTION auth_find_refresh_token(p_hash bytea)
RETURNS TABLE (token_id uuid, session_id uuid, user_id uuid, token_status text,
               token_expires_at timestamptz, session_status text, session_expires_at timestamptz)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    SELECT t.id, t.session_id, t.user_id, t.status, t.expires_at, s.status, s.expires_at
      FROM refresh_tokens t JOIN sessions s ON s.id = t.session_id
     WHERE t.token_hash = p_hash
$$;

CREATE FUNCTION auth_find_reset_token(p_hash bytea)
RETURNS TABLE (id uuid, user_id uuid, expires_at timestamptz, used_at timestamptz)
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = public, pg_temp
AS $$
    SELECT r.id, r.user_id, r.expires_at, r.used_at FROM password_reset_tokens r WHERE r.token_hash = p_hash
$$;

REVOKE ALL ON FUNCTION auth_lookup_user(text), auth_register_user(uuid, text, text, text, text),
    auth_find_refresh_token(bytea), auth_find_reset_token(bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION auth_lookup_user(text), auth_register_user(uuid, text, text, text, text),
    auth_find_refresh_token(bytea), auth_find_reset_token(bytea) TO crm_app;
