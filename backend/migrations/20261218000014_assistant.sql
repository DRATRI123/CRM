-- =============================================================================
-- Phase 10: AI assistant.
--
-- Conversations are private to the person who started them: row-level
-- security checks the company AND the user, so not even a company admin can
-- read someone else's questions through the API.
--
-- The assistant itself never reads tables directly. The intelligence service
-- answers by calling read-only API endpoints with a short-lived delegation
-- token for the asking user, so every number it sees has passed that user's
-- permission and scope checks.
-- =============================================================================

INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('ai.assistant.view', 'ai', 'assistant', 'view', 'Ask the AI assistant about data you can already see', false);

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('admin',    'ai.assistant.view', 'company'),
    ('manager',  'ai.assistant.view', 'company'),
    ('employee', 'ai.assistant.view', 'company');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'ai.%'
ON CONFLICT DO NOTHING;

CREATE TABLE assistant_conversations (
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    id          uuid        NOT NULL,
    user_id     uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    title       text        NOT NULL CHECK (char_length(title) BETWEEN 1 AND 120),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    PRIMARY KEY (company_id, id)
);
CREATE INDEX assistant_conversations_user ON assistant_conversations (company_id, user_id, updated_at DESC)
    WHERE deleted_at IS NULL;

CREATE TABLE assistant_messages (
    company_id      uuid        NOT NULL,
    id              uuid        NOT NULL,
    conversation_id uuid        NOT NULL,
    role            text        NOT NULL CHECK (role IN ('user', 'assistant')),
    content         text        NOT NULL CHECK (char_length(content) <= 40000),
    -- Charts and tables the answer was built from: [{kind, title, spec, result}].
    artifacts       jsonb       NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(artifacts) = 'array'),
    -- Which read-only tools ran: [{name, ok}]. Shown to the user for transparency.
    tools           jsonb       NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(tools) = 'array'),
    -- 'complete', 'refused', 'truncated', 'failed'.
    outcome         text        NOT NULL DEFAULT 'complete'
                    CHECK (outcome IN ('complete', 'refused', 'truncated', 'failed')),
    input_tokens    integer     NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
    output_tokens   integer     NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
    created_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (company_id, id),
    FOREIGN KEY (company_id, conversation_id) REFERENCES assistant_conversations (company_id, id) ON DELETE CASCADE
);
CREATE INDEX assistant_messages_conversation ON assistant_messages (company_id, conversation_id, created_at);

ALTER TABLE assistant_conversations ENABLE ROW LEVEL SECURITY;
ALTER TABLE assistant_messages      ENABLE ROW LEVEL SECURITY;
CREATE POLICY own_conversations ON assistant_conversations FOR ALL TO crm_app
    USING (company_id = app_current_company() AND user_id = app_current_user())
    WITH CHECK (company_id = app_current_company() AND user_id = app_current_user());
CREATE POLICY own_messages ON assistant_messages FOR ALL TO crm_app
    USING (company_id = app_current_company() AND EXISTS (
        SELECT 1 FROM assistant_conversations c
         WHERE c.company_id = assistant_messages.company_id
           AND c.id = assistant_messages.conversation_id
           AND c.user_id = app_current_user()))
    WITH CHECK (company_id = app_current_company() AND EXISTS (
        SELECT 1 FROM assistant_conversations c
         WHERE c.company_id = assistant_messages.company_id
           AND c.id = assistant_messages.conversation_id
           AND c.user_id = app_current_user()));
GRANT SELECT, INSERT, UPDATE, DELETE ON assistant_conversations, assistant_messages TO crm_app;
