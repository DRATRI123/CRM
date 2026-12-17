-- =============================================================================
-- Phase 5: CRM & customers — leads (sources, assignment, scoring, duplicate
-- detection, conversion), customers (individual / business), contacts,
-- addresses, the activity timeline, notes and saved segments.
-- =============================================================================

-- ---------------------------------------------------------------------------
-- Permission catalog (must match backend/src/authz/catalog.rs)
-- ---------------------------------------------------------------------------
INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('crm.leads.view',       'crm', 'leads',     'view',   'View leads and their timeline',                false),
    ('crm.leads.create',     'crm', 'leads',     'create', 'Create leads',                                 false),
    ('crm.leads.edit',       'crm', 'leads',     'edit',   'Edit leads, change status and convert them',   false),
    ('crm.leads.delete',     'crm', 'leads',     'delete', 'Delete leads',                                 true),
    ('crm.leads.assign',     'crm', 'leads',     'assign', 'Assign leads to people',                       false),
    ('crm.customers.view',   'crm', 'customers', 'view',   'View customers, contacts and their timeline',  false),
    ('crm.customers.create', 'crm', 'customers', 'create', 'Create customers',                             false),
    ('crm.customers.edit',   'crm', 'customers', 'edit',   'Edit customers, contacts and addresses',       false),
    ('crm.customers.delete', 'crm', 'customers', 'delete', 'Delete customers',                             true),
    ('crm.customers.assign', 'crm', 'customers', 'assign', 'Change the owner of customers',                false),
    ('crm.sources.manage',   'crm', 'sources',   'manage', 'Manage lead sources',                          false),
    ('crm.segments.manage',  'crm', 'segments',  'manage', 'Create and edit shared customer segments',     false);

INSERT INTO role_template_permissions (template_key, permission_key, scope)
SELECT 'admin', key, 'company' FROM permissions WHERE module = 'crm';

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('manager',  'crm.leads.view',       'team'),
    ('manager',  'crm.leads.create',     'team'),
    ('manager',  'crm.leads.edit',       'team'),
    ('manager',  'crm.leads.assign',     'team'),
    ('manager',  'crm.customers.view',   'team'),
    ('manager',  'crm.customers.create', 'team'),
    ('manager',  'crm.customers.edit',   'team'),
    ('manager',  'crm.customers.assign', 'team'),
    ('manager',  'crm.segments.manage',  'company'),
    ('employee', 'crm.leads.view',       'own'),
    ('employee', 'crm.leads.create',     'own'),
    ('employee', 'crm.leads.edit',       'own'),
    ('employee', 'crm.customers.view',   'own'),
    ('employee', 'crm.customers.create', 'own'),
    ('employee', 'crm.customers.edit',   'own');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'crm.%'
ON CONFLICT DO NOTHING;

-- ---------------------------------------------------------------------------
-- Versioning that ignores derived columns: a new activity refreshes a
-- record's score and last-activity time without invalidating the version an
-- open edit form holds.
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_touch_crm_row() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF (to_jsonb(NEW) - '{score,last_activity_at,updated_at,version,phone_key}'::text[])
       = (to_jsonb(OLD) - '{score,last_activity_at,updated_at,version,phone_key}'::text[]) THEN
        RETURN NEW;
    END IF;
    NEW.updated_at := now();
    NEW.version := OLD.version + 1;
    RETURN NEW;
END $$;

-- Digits of a phone number, last ten kept (national number), for matching.
CREATE FUNCTION app_phone_key(p text) RETURNS text
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT NULLIF(right(regexp_replace(coalesce(p, ''), '\D', '', 'g'), 10), '')
$$;

-- ---------------------------------------------------------------------------
-- Lead sources
-- ---------------------------------------------------------------------------
CREATE TABLE lead_sources (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    is_active   boolean     NOT NULL DEFAULT true,
    sort_order  integer     NOT NULL DEFAULT 0,
    created_at  timestamptz NOT NULL DEFAULT now(),
    UNIQUE (company_id, id)
);
CREATE UNIQUE INDEX lead_sources_name_uq ON lead_sources (company_id, lower(name));

-- ---------------------------------------------------------------------------
-- Customers
-- ---------------------------------------------------------------------------
CREATE TABLE customers (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id        uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    kind              text        NOT NULL CHECK (kind IN ('individual', 'business')),
    display_name      text        NOT NULL CHECK (length(display_name) BETWEEN 1 AND 200),
    legal_name        text        CHECK (legal_name IS NULL OR length(legal_name) <= 200),
    email             text        CHECK (email IS NULL OR length(email) <= 254),
    phone             text        CHECK (phone IS NULL OR length(phone) <= 32),
    phone_key         text        GENERATED ALWAYS AS (app_phone_key(phone)) STORED,
    website           text        CHECK (website IS NULL OR length(website) <= 200),
    tax_id            text        CHECK (tax_id IS NULL OR length(tax_id) <= 32),
    industry          text        CHECK (industry IS NULL OR length(industry) <= 80),
    status            text        NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive')),
    tags              text[]      NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 20),
    source_id         uuid,
    lead_id           uuid,
    owner_user_id     uuid        REFERENCES users (id),
    branch_id         uuid,
    department_id     uuid,
    last_activity_at  timestamptz,
    created_by        uuid        REFERENCES users (id),
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    version           integer     NOT NULL DEFAULT 1,
    deleted_at        timestamptz,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, source_id) REFERENCES lead_sources (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id)
);
CREATE INDEX customers_company_idx ON customers (company_id, display_name) WHERE deleted_at IS NULL;
CREATE INDEX customers_email_idx ON customers (company_id, lower(email)) WHERE deleted_at IS NULL AND email IS NOT NULL;
CREATE INDEX customers_phone_idx ON customers (company_id, phone_key) WHERE deleted_at IS NULL AND phone_key IS NOT NULL;
CREATE INDEX customers_owner_idx ON customers (company_id, owner_user_id) WHERE deleted_at IS NULL;
CREATE INDEX customers_tags_idx ON customers USING gin (tags);
CREATE TRIGGER customers_touch BEFORE UPDATE ON customers FOR EACH ROW EXECUTE FUNCTION app_touch_crm_row();

-- ---------------------------------------------------------------------------
-- Leads
-- ---------------------------------------------------------------------------
CREATE TABLE leads (
    id                     uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id             uuid          NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    full_name              text          NOT NULL CHECK (length(full_name) BETWEEN 1 AND 200),
    company_name           text          CHECK (company_name IS NULL OR length(company_name) <= 200),
    title                  text          CHECK (title IS NULL OR length(title) <= 120),
    email                  text          CHECK (email IS NULL OR length(email) <= 254),
    phone                  text          CHECK (phone IS NULL OR length(phone) <= 32),
    phone_key              text          GENERATED ALWAYS AS (app_phone_key(phone)) STORED,
    source_id              uuid,
    status                 text          NOT NULL DEFAULT 'new'
                                         CHECK (status IN ('new', 'contacted', 'qualified', 'unqualified', 'lost', 'converted')),
    score                  smallint      NOT NULL DEFAULT 0 CHECK (score BETWEEN 0 AND 100),
    estimated_value        numeric(14,2) CHECK (estimated_value IS NULL OR estimated_value >= 0),
    currency               char(3),
    tags                   text[]        NOT NULL DEFAULT '{}' CHECK (cardinality(tags) <= 20),
    address                jsonb         NOT NULL DEFAULT '{}',
    description            text          CHECK (description IS NULL OR length(description) <= 4000),
    lost_reason            text          CHECK (lost_reason IS NULL OR length(lost_reason) <= 500),
    owner_user_id          uuid          REFERENCES users (id),
    branch_id              uuid,
    department_id          uuid,
    converted_customer_id  uuid,
    converted_at           timestamptz,
    last_activity_at       timestamptz,
    created_by             uuid          REFERENCES users (id),
    created_at             timestamptz   NOT NULL DEFAULT now(),
    updated_at             timestamptz   NOT NULL DEFAULT now(),
    version                integer       NOT NULL DEFAULT 1,
    deleted_at             timestamptz,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, source_id) REFERENCES lead_sources (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id),
    FOREIGN KEY (company_id, converted_customer_id) REFERENCES customers (company_id, id),
    CHECK ((status = 'converted') = (converted_customer_id IS NOT NULL))
);
CREATE INDEX leads_company_idx ON leads (company_id, status, created_at DESC) WHERE deleted_at IS NULL;
CREATE INDEX leads_email_idx ON leads (company_id, lower(email)) WHERE deleted_at IS NULL AND email IS NOT NULL;
CREATE INDEX leads_phone_idx ON leads (company_id, phone_key) WHERE deleted_at IS NULL AND phone_key IS NOT NULL;
CREATE INDEX leads_owner_idx ON leads (company_id, owner_user_id) WHERE deleted_at IS NULL;
CREATE INDEX leads_tags_idx ON leads USING gin (tags);
CREATE TRIGGER leads_touch BEFORE UPDATE ON leads FOR EACH ROW EXECUTE FUNCTION app_touch_crm_row();

ALTER TABLE customers ADD FOREIGN KEY (company_id, lead_id) REFERENCES leads (company_id, id);

-- ---------------------------------------------------------------------------
-- Contacts (people at a customer) and addresses
-- ---------------------------------------------------------------------------
CREATE TABLE customer_contacts (
    id           uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id   uuid        NOT NULL,
    customer_id  uuid        NOT NULL,
    full_name    text        NOT NULL CHECK (length(full_name) BETWEEN 1 AND 200),
    title        text        CHECK (title IS NULL OR length(title) <= 120),
    email        text        CHECK (email IS NULL OR length(email) <= 254),
    phone        text        CHECK (phone IS NULL OR length(phone) <= 32),
    is_primary   boolean     NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      integer     NOT NULL DEFAULT 1,
    FOREIGN KEY (company_id, customer_id) REFERENCES customers (company_id, id) ON DELETE CASCADE
);
CREATE INDEX customer_contacts_customer_idx ON customer_contacts (customer_id);
CREATE UNIQUE INDEX customer_contacts_primary_uq ON customer_contacts (customer_id) WHERE is_primary;
CREATE TRIGGER customer_contacts_touch BEFORE UPDATE ON customer_contacts FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE customer_addresses (
    id           uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id   uuid        NOT NULL,
    customer_id  uuid        NOT NULL,
    label        text        NOT NULL CHECK (label IN ('billing', 'shipping', 'office', 'home', 'other')),
    address      jsonb       NOT NULL,
    is_default   boolean     NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now(),
    version      integer     NOT NULL DEFAULT 1,
    FOREIGN KEY (company_id, customer_id) REFERENCES customers (company_id, id) ON DELETE CASCADE
);
CREATE INDEX customer_addresses_customer_idx ON customer_addresses (customer_id);
CREATE UNIQUE INDEX customer_addresses_default_uq ON customer_addresses (customer_id) WHERE is_default;
CREATE TRIGGER customer_addresses_touch BEFORE UPDATE ON customer_addresses FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Activity timeline: notes, calls, meetings, emails and system events on a
-- lead or a customer. A converted lead's history stays attached to the lead
-- and is shown on the customer through customers.lead_id.
-- ---------------------------------------------------------------------------
CREATE TABLE crm_activities (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id     uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    lead_id        uuid,
    customer_id    uuid,
    kind           text        NOT NULL CHECK (kind IN ('note', 'call', 'meeting', 'email', 'system')),
    body           text        NOT NULL CHECK (length(body) BETWEEN 1 AND 10000),
    -- For system events: a machine-readable event name and its data.
    event          text,
    data           jsonb       NOT NULL DEFAULT '{}',
    occurred_at    timestamptz NOT NULL DEFAULT now(),
    author_user_id uuid        REFERENCES users (id),
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    version        integer     NOT NULL DEFAULT 1,
    FOREIGN KEY (company_id, lead_id) REFERENCES leads (company_id, id) ON DELETE CASCADE,
    FOREIGN KEY (company_id, customer_id) REFERENCES customers (company_id, id) ON DELETE CASCADE,
    CHECK ((lead_id IS NULL) <> (customer_id IS NULL)),
    CHECK ((kind = 'system') = (event IS NOT NULL))
);
CREATE INDEX crm_activities_lead_idx ON crm_activities (lead_id, occurred_at DESC) WHERE lead_id IS NOT NULL;
CREATE INDEX crm_activities_customer_idx ON crm_activities (customer_id, occurred_at DESC) WHERE customer_id IS NOT NULL;
CREATE TRIGGER crm_activities_touch BEFORE UPDATE ON crm_activities FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Saved customer segments (criteria evaluated in SQL at query time).
-- ---------------------------------------------------------------------------
CREATE TABLE crm_segments (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    description text        CHECK (description IS NULL OR length(description) <= 300),
    criteria    jsonb       NOT NULL,
    color       text        NOT NULL DEFAULT '#0F6E5F' CHECK (color ~ '^#[0-9A-Fa-f]{6}$'),
    created_by  uuid        REFERENCES users (id),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     integer     NOT NULL DEFAULT 1
);
CREATE UNIQUE INDEX crm_segments_name_uq ON crm_segments (company_id, lower(name));
CREATE TRIGGER crm_segments_touch BEFORE UPDATE ON crm_segments FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Row-level security
-- ---------------------------------------------------------------------------
ALTER TABLE lead_sources       ENABLE ROW LEVEL SECURITY;
ALTER TABLE customers          ENABLE ROW LEVEL SECURITY;
ALTER TABLE leads              ENABLE ROW LEVEL SECURITY;
ALTER TABLE customer_contacts  ENABLE ROW LEVEL SECURITY;
ALTER TABLE customer_addresses ENABLE ROW LEVEL SECURITY;
ALTER TABLE crm_activities     ENABLE ROW LEVEL SECURITY;
ALTER TABLE crm_segments       ENABLE ROW LEVEL SECURITY;

CREATE POLICY tenant_isolation ON lead_sources FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON customers FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON leads FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON customer_contacts FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON customer_addresses FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON crm_activities FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON crm_segments FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());

GRANT SELECT, INSERT, UPDATE, DELETE ON lead_sources, customers, leads, customer_contacts,
    customer_addresses, crm_activities, crm_segments TO crm_app;
GRANT EXECUTE ON FUNCTION app_phone_key(text) TO crm_app;

-- ---------------------------------------------------------------------------
-- Provisioning: default lead sources in the company's language.
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_seed_crm_defaults(p_company uuid, p_sources text[])
RETURNS void LANGUAGE sql AS $$
    INSERT INTO lead_sources (company_id, name, sort_order)
    SELECT p_company, s.name, s.ord::int
      FROM unnest(p_sources) WITH ORDINALITY AS s(name, ord)
    ON CONFLICT DO NOTHING;
$$;
GRANT EXECUTE ON FUNCTION app_seed_crm_defaults(uuid, text[]) TO crm_app;

SELECT app_seed_crm_defaults(id, ARRAY['Website', 'Referral', 'Walk-in', 'Phone call', 'Social media', 'Campaign'])
  FROM companies;
