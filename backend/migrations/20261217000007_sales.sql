-- =============================================================================
-- Phase 6a: Sales — pipelines and stages, opportunities (board with ordered
-- cards), quotations and sales orders with priced lines, sales targets with
-- commission rates.
-- =============================================================================

-- ---------------------------------------------------------------------------
-- Permission catalog (must match backend/src/authz/catalog.rs)
-- ---------------------------------------------------------------------------
INSERT INTO permissions (key, module, resource, action, description, is_sensitive) VALUES
    ('sales.opportunities.view',   'sales', 'opportunities', 'view',   'View opportunities and the pipeline board',      false),
    ('sales.opportunities.create', 'sales', 'opportunities', 'create', 'Create opportunities',                           false),
    ('sales.opportunities.edit',   'sales', 'opportunities', 'edit',   'Edit opportunities and move them between stages', false),
    ('sales.opportunities.delete', 'sales', 'opportunities', 'delete', 'Delete opportunities',                           true),
    ('sales.opportunities.assign', 'sales', 'opportunities', 'assign', 'Change the owner of opportunities',              false),
    ('sales.quotes.view',          'sales', 'quotes',        'view',   'View quotations',                                false),
    ('sales.quotes.create',        'sales', 'quotes',        'create', 'Create quotations',                              false),
    ('sales.quotes.edit',          'sales', 'quotes',        'edit',   'Edit, send and record answers to quotations',    false),
    ('sales.quotes.delete',        'sales', 'quotes',        'delete', 'Delete draft quotations',                        true),
    ('sales.orders.view',          'sales', 'orders',        'view',   'View sales orders',                              false),
    ('sales.orders.create',        'sales', 'orders',        'create', 'Create sales orders and convert quotations',     false),
    ('sales.orders.edit',          'sales', 'orders',        'edit',   'Edit, fulfil and cancel sales orders',           false),
    ('sales.pipelines.manage',     'sales', 'pipelines',     'manage', 'Manage pipelines and their stages',              false),
    ('sales.targets.view',         'sales', 'targets',       'view',   'View sales targets, achievement and commission', false),
    ('sales.targets.manage',       'sales', 'targets',       'manage', 'Set sales targets and commission rates',         true);

INSERT INTO role_template_permissions (template_key, permission_key, scope)
SELECT 'admin', key, 'company' FROM permissions WHERE module = 'sales';

INSERT INTO role_template_permissions (template_key, permission_key, scope) VALUES
    ('manager',  'sales.opportunities.view',   'team'),
    ('manager',  'sales.opportunities.create', 'team'),
    ('manager',  'sales.opportunities.edit',   'team'),
    ('manager',  'sales.opportunities.assign', 'team'),
    ('manager',  'sales.quotes.view',          'team'),
    ('manager',  'sales.quotes.create',        'team'),
    ('manager',  'sales.quotes.edit',          'team'),
    ('manager',  'sales.orders.view',          'team'),
    ('manager',  'sales.orders.create',        'team'),
    ('manager',  'sales.orders.edit',          'team'),
    ('manager',  'sales.targets.view',         'team'),
    ('employee', 'sales.opportunities.view',   'own'),
    ('employee', 'sales.opportunities.create', 'own'),
    ('employee', 'sales.opportunities.edit',   'own'),
    ('employee', 'sales.quotes.view',          'own'),
    ('employee', 'sales.quotes.create',        'own'),
    ('employee', 'sales.quotes.edit',          'own'),
    ('employee', 'sales.orders.view',          'own'),
    ('employee', 'sales.orders.create',        'own'),
    ('employee', 'sales.targets.view',         'own');

INSERT INTO role_permissions (company_id, role_id, permission_key, scope)
SELECT r.company_id, r.id, t.permission_key, t.scope
  FROM roles r
  JOIN role_template_permissions t ON t.template_key = r.template_key
 WHERE r.is_system AND t.permission_key LIKE 'sales.%'
ON CONFLICT DO NOTHING;

-- ---------------------------------------------------------------------------
-- Pipelines and stages
-- ---------------------------------------------------------------------------
CREATE TABLE pipelines (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 80),
    is_default  boolean     NOT NULL DEFAULT false,
    is_active   boolean     NOT NULL DEFAULT true,
    sort_order  integer     NOT NULL DEFAULT 0,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    CHECK (is_active OR NOT is_default)
);
CREATE UNIQUE INDEX pipelines_name_uq ON pipelines (company_id, lower(name));
CREATE UNIQUE INDEX pipelines_default_uq ON pipelines (company_id) WHERE is_default;
CREATE TRIGGER pipelines_touch BEFORE UPDATE ON pipelines FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE pipeline_stages (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id  uuid        NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    pipeline_id uuid        NOT NULL,
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    -- open stages hold work in progress; won and lost close the opportunity.
    kind        text        NOT NULL DEFAULT 'open' CHECK (kind IN ('open', 'won', 'lost')),
    probability smallint    NOT NULL CHECK (probability BETWEEN 0 AND 100),
    sort_order  integer     NOT NULL DEFAULT 0,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    version     integer     NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    UNIQUE (company_id, pipeline_id, id),
    FOREIGN KEY (company_id, pipeline_id) REFERENCES pipelines (company_id, id) ON DELETE CASCADE,
    CHECK (kind <> 'won' OR probability = 100),
    CHECK (kind <> 'lost' OR probability = 0)
);
CREATE UNIQUE INDEX pipeline_stages_name_uq ON pipeline_stages (pipeline_id, lower(name));
CREATE TRIGGER pipeline_stages_touch BEFORE UPDATE ON pipeline_stages FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Opportunities
-- ---------------------------------------------------------------------------
CREATE TABLE opportunities (
    id                  uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id          uuid             NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    title               text             NOT NULL CHECK (length(title) BETWEEN 1 AND 200),
    customer_id         uuid,
    lead_id             uuid,
    pipeline_id         uuid             NOT NULL,
    stage_id            uuid             NOT NULL,
    -- Mirrors the stage's kind so lists and reports need no join.
    status              text             NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'won', 'lost')),
    amount              numeric(14,2)    NOT NULL DEFAULT 0 CHECK (amount >= 0),
    currency            char(3)          NOT NULL,
    -- Copied from the stage on every move; editable for a better forecast.
    probability         smallint         NOT NULL CHECK (probability BETWEEN 0 AND 100),
    expected_close_date date,
    closed_at           timestamptz,
    lost_reason         text             CHECK (lost_reason IS NULL OR length(lost_reason) <= 500),
    description         text             CHECK (description IS NULL OR length(description) <= 4000),
    -- Order of cards within a stage (ascending).
    position            double precision NOT NULL DEFAULT 0,
    owner_user_id       uuid             REFERENCES users (id),
    branch_id           uuid,
    department_id       uuid,
    last_activity_at    timestamptz,
    created_by          uuid             REFERENCES users (id),
    created_at          timestamptz      NOT NULL DEFAULT now(),
    updated_at          timestamptz      NOT NULL DEFAULT now(),
    version             integer          NOT NULL DEFAULT 1,
    deleted_at          timestamptz,
    UNIQUE (company_id, id),
    FOREIGN KEY (company_id, customer_id) REFERENCES customers (company_id, id),
    FOREIGN KEY (company_id, lead_id) REFERENCES leads (company_id, id),
    FOREIGN KEY (company_id, pipeline_id, stage_id) REFERENCES pipeline_stages (company_id, pipeline_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id),
    CHECK ((status = 'open') = (closed_at IS NULL))
);
CREATE INDEX opportunities_board_idx ON opportunities (company_id, pipeline_id, stage_id, position) WHERE deleted_at IS NULL;
CREATE INDEX opportunities_customer_idx ON opportunities (customer_id) WHERE deleted_at IS NULL AND customer_id IS NOT NULL;
CREATE INDEX opportunities_owner_idx ON opportunities (company_id, owner_user_id) WHERE deleted_at IS NULL;
CREATE TRIGGER opportunities_touch BEFORE UPDATE ON opportunities FOR EACH ROW EXECUTE FUNCTION app_touch_crm_row();

-- The activity timeline also serves opportunities.
ALTER TABLE crm_activities ADD COLUMN opportunity_id uuid;
ALTER TABLE crm_activities ADD FOREIGN KEY (company_id, opportunity_id)
    REFERENCES opportunities (company_id, id) ON DELETE CASCADE;
ALTER TABLE crm_activities DROP CONSTRAINT crm_activities_check;
ALTER TABLE crm_activities ADD CONSTRAINT crm_activities_one_parent
    CHECK (num_nonnulls(lead_id, customer_id, opportunity_id) = 1);
CREATE INDEX crm_activities_opportunity_idx ON crm_activities (opportunity_id, occurred_at DESC)
    WHERE opportunity_id IS NOT NULL;

-- ---------------------------------------------------------------------------
-- Document numbers: Q-2026-0001, SO-2026-0001, … gap-free per company,
-- kind and year (the row lock serialises concurrent issuers).
-- ---------------------------------------------------------------------------
CREATE TABLE document_sequences (
    company_id uuid    NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    kind       text    NOT NULL CHECK (kind IN ('quotation', 'sales_order')),
    year       integer NOT NULL CHECK (year BETWEEN 2000 AND 9999),
    last_value integer NOT NULL CHECK (last_value > 0),
    PRIMARY KEY (company_id, kind, year)
);

CREATE FUNCTION app_next_document_number(p_kind text, p_prefix text, p_year integer)
RETURNS text LANGUAGE sql AS $$
    INSERT INTO document_sequences AS s (company_id, kind, year, last_value)
    VALUES (app_current_company(), p_kind, p_year, 1)
    ON CONFLICT (company_id, kind, year) DO UPDATE SET last_value = s.last_value + 1
    RETURNING p_prefix || '-' || p_year || '-' || lpad(last_value::text, 4, '0')
$$;

-- ---------------------------------------------------------------------------
-- Quotations and sales orders (same money columns; totals are recomputed by
-- the API from the lines inside the same transaction).
-- ---------------------------------------------------------------------------
CREATE TABLE quotations (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid          NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    number          text          NOT NULL,
    customer_id     uuid          NOT NULL,
    opportunity_id  uuid,
    status          text          NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'sent', 'accepted', 'declined')),
    issue_date      date          NOT NULL,
    valid_until     date          NOT NULL,
    currency        char(3)       NOT NULL,
    subtotal        numeric(16,2) NOT NULL DEFAULT 0,
    discount_total  numeric(16,2) NOT NULL DEFAULT 0,
    tax_total       numeric(16,2) NOT NULL DEFAULT 0,
    total           numeric(16,2) NOT NULL DEFAULT 0,
    notes           text          CHECK (notes IS NULL OR length(notes) <= 4000),
    terms           text          CHECK (terms IS NULL OR length(terms) <= 4000),
    sent_at         timestamptz,
    decided_at      timestamptz,
    owner_user_id   uuid          REFERENCES users (id),
    branch_id       uuid,
    department_id   uuid,
    created_by      uuid          REFERENCES users (id),
    created_at      timestamptz   NOT NULL DEFAULT now(),
    updated_at      timestamptz   NOT NULL DEFAULT now(),
    version         integer       NOT NULL DEFAULT 1,
    deleted_at      timestamptz,
    UNIQUE (company_id, id),
    UNIQUE (company_id, number),
    FOREIGN KEY (company_id, customer_id) REFERENCES customers (company_id, id),
    FOREIGN KEY (company_id, opportunity_id) REFERENCES opportunities (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id),
    CHECK (valid_until >= issue_date)
);
CREATE INDEX quotations_company_idx ON quotations (company_id, issue_date DESC) WHERE deleted_at IS NULL;
CREATE INDEX quotations_customer_idx ON quotations (customer_id) WHERE deleted_at IS NULL;
CREATE INDEX quotations_opportunity_idx ON quotations (opportunity_id) WHERE deleted_at IS NULL AND opportunity_id IS NOT NULL;
CREATE TRIGGER quotations_touch BEFORE UPDATE ON quotations FOR EACH ROW EXECUTE FUNCTION app_touch_row();

CREATE TABLE sales_orders (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid          NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    number          text          NOT NULL,
    customer_id     uuid          NOT NULL,
    quotation_id    uuid,
    opportunity_id  uuid,
    status          text          NOT NULL DEFAULT 'confirmed' CHECK (status IN ('confirmed', 'fulfilled', 'cancelled')),
    order_date      date          NOT NULL,
    delivery_date   date,
    currency        char(3)       NOT NULL,
    subtotal        numeric(16,2) NOT NULL DEFAULT 0,
    discount_total  numeric(16,2) NOT NULL DEFAULT 0,
    tax_total       numeric(16,2) NOT NULL DEFAULT 0,
    total           numeric(16,2) NOT NULL DEFAULT 0,
    notes           text          CHECK (notes IS NULL OR length(notes) <= 4000),
    fulfilled_at    timestamptz,
    cancelled_at    timestamptz,
    cancel_reason   text          CHECK (cancel_reason IS NULL OR length(cancel_reason) <= 500),
    owner_user_id   uuid          REFERENCES users (id),
    branch_id       uuid,
    department_id   uuid,
    created_by      uuid          REFERENCES users (id),
    created_at      timestamptz   NOT NULL DEFAULT now(),
    updated_at      timestamptz   NOT NULL DEFAULT now(),
    version         integer       NOT NULL DEFAULT 1,
    UNIQUE (company_id, id),
    UNIQUE (company_id, number),
    FOREIGN KEY (company_id, customer_id) REFERENCES customers (company_id, id),
    FOREIGN KEY (company_id, quotation_id) REFERENCES quotations (company_id, id),
    FOREIGN KEY (company_id, opportunity_id) REFERENCES opportunities (company_id, id),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id),
    CHECK ((status = 'fulfilled') = (fulfilled_at IS NOT NULL)),
    CHECK ((status = 'cancelled') = (cancelled_at IS NOT NULL))
);
CREATE UNIQUE INDEX sales_orders_quotation_uq ON sales_orders (quotation_id) WHERE quotation_id IS NOT NULL;
CREATE INDEX sales_orders_company_idx ON sales_orders (company_id, order_date DESC);
CREATE INDEX sales_orders_owner_idx ON sales_orders (company_id, owner_user_id, order_date);
CREATE INDEX sales_orders_customer_idx ON sales_orders (customer_id);
CREATE TRIGGER sales_orders_touch BEFORE UPDATE ON sales_orders FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- Both line tables share one shape: gross = qty × price, net = gross less the
-- discount, tax on net; every amount rounded to 2 places.
CREATE TABLE quotation_lines (
    id           uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id   uuid          NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    document_id  uuid          NOT NULL,
    position     smallint      NOT NULL CHECK (position BETWEEN 0 AND 199),
    description  text          NOT NULL CHECK (length(description) BETWEEN 1 AND 500),
    quantity     numeric(12,3) NOT NULL CHECK (quantity > 0),
    unit         text          CHECK (unit IS NULL OR length(unit) <= 16),
    unit_price   numeric(14,2) NOT NULL CHECK (unit_price >= 0),
    discount_pct numeric(5,2)  NOT NULL DEFAULT 0 CHECK (discount_pct BETWEEN 0 AND 100),
    tax_pct      numeric(5,2)  NOT NULL DEFAULT 0 CHECK (tax_pct BETWEEN 0 AND 100),
    gross        numeric(16,2) NOT NULL,
    net          numeric(16,2) NOT NULL,
    tax          numeric(16,2) NOT NULL,
    UNIQUE (document_id, position),
    FOREIGN KEY (company_id, document_id) REFERENCES quotations (company_id, id) ON DELETE CASCADE
);
CREATE TABLE sales_order_lines (LIKE quotation_lines INCLUDING DEFAULTS INCLUDING CONSTRAINTS);
ALTER TABLE sales_order_lines ADD PRIMARY KEY (id);
ALTER TABLE sales_order_lines ADD UNIQUE (document_id, position);
ALTER TABLE sales_order_lines ADD FOREIGN KEY (company_id) REFERENCES companies (id) ON DELETE CASCADE;
ALTER TABLE sales_order_lines ADD FOREIGN KEY (company_id, document_id)
    REFERENCES sales_orders (company_id, id) ON DELETE CASCADE;

-- ---------------------------------------------------------------------------
-- Sales targets: an amount to reach in a period, and the commission rate on
-- what is reached (confirmed and fulfilled orders owned by the person).
-- ---------------------------------------------------------------------------
CREATE TABLE sales_targets (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    company_id      uuid          NOT NULL REFERENCES companies (id) ON DELETE CASCADE,
    user_id         uuid          NOT NULL REFERENCES users (id),
    period_start    date          NOT NULL,
    period_end      date          NOT NULL,
    amount          numeric(14,2) NOT NULL CHECK (amount > 0),
    currency        char(3)       NOT NULL,
    commission_rate numeric(5,2)  NOT NULL DEFAULT 0 CHECK (commission_rate BETWEEN 0 AND 100),
    note            text          CHECK (note IS NULL OR length(note) <= 500),
    branch_id       uuid,
    department_id   uuid,
    created_by      uuid          REFERENCES users (id),
    created_at      timestamptz   NOT NULL DEFAULT now(),
    updated_at      timestamptz   NOT NULL DEFAULT now(),
    version         integer       NOT NULL DEFAULT 1,
    UNIQUE (company_id, user_id, period_start, period_end),
    FOREIGN KEY (company_id, branch_id) REFERENCES branches (company_id, id),
    FOREIGN KEY (company_id, department_id) REFERENCES departments (company_id, id),
    CHECK (period_end >= period_start AND period_end - period_start <= 366)
);
CREATE INDEX sales_targets_period_idx ON sales_targets (company_id, period_start, period_end);
CREATE TRIGGER sales_targets_touch BEFORE UPDATE ON sales_targets FOR EACH ROW EXECUTE FUNCTION app_touch_row();

-- ---------------------------------------------------------------------------
-- Row-level security
-- ---------------------------------------------------------------------------
ALTER TABLE pipelines          ENABLE ROW LEVEL SECURITY;
ALTER TABLE pipeline_stages    ENABLE ROW LEVEL SECURITY;
ALTER TABLE opportunities      ENABLE ROW LEVEL SECURITY;
ALTER TABLE document_sequences ENABLE ROW LEVEL SECURITY;
ALTER TABLE quotations         ENABLE ROW LEVEL SECURITY;
ALTER TABLE quotation_lines    ENABLE ROW LEVEL SECURITY;
ALTER TABLE sales_orders       ENABLE ROW LEVEL SECURITY;
ALTER TABLE sales_order_lines  ENABLE ROW LEVEL SECURITY;
ALTER TABLE sales_targets      ENABLE ROW LEVEL SECURITY;

CREATE POLICY tenant_isolation ON pipelines FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON pipeline_stages FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON opportunities FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON document_sequences FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON quotations FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON quotation_lines FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON sales_orders FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON sales_order_lines FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());
CREATE POLICY tenant_isolation ON sales_targets FOR ALL TO crm_app
    USING (company_id = app_current_company()) WITH CHECK (company_id = app_current_company());

GRANT SELECT, INSERT, UPDATE, DELETE ON pipelines, pipeline_stages, opportunities, quotations,
    quotation_lines, sales_orders, sales_order_lines, sales_targets TO crm_app;
GRANT SELECT, INSERT, UPDATE ON document_sequences TO crm_app;
GRANT EXECUTE ON FUNCTION app_next_document_number(text, text, integer) TO crm_app;

-- ---------------------------------------------------------------------------
-- Provisioning: one default pipeline in the company's language. Stage names
-- come in this order: four open stages, then won, then lost.
-- ---------------------------------------------------------------------------
CREATE FUNCTION app_seed_sales_defaults(p_company uuid, p_pipeline text, p_stages text[])
RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    v_pipeline uuid;
    v_prob smallint[] := ARRAY[10, 25, 50, 75, 100, 0];
    v_kind text[] := ARRAY['open', 'open', 'open', 'open', 'won', 'lost'];
BEGIN
    IF cardinality(p_stages) <> 6 THEN
        RAISE EXCEPTION 'expected 6 stage names';
    END IF;
    INSERT INTO pipelines (company_id, name, is_default) VALUES (p_company, p_pipeline, true)
    RETURNING id INTO v_pipeline;
    INSERT INTO pipeline_stages (company_id, pipeline_id, name, kind, probability, sort_order)
    SELECT p_company, v_pipeline, p_stages[i], v_kind[i], v_prob[i], i
      FROM generate_series(1, 6) i;
END $$;
GRANT EXECUTE ON FUNCTION app_seed_sales_defaults(uuid, text, text[]) TO crm_app;

SELECT app_seed_sales_defaults(id, 'Sales',
       ARRAY['Qualification', 'Needs analysis', 'Proposal', 'Negotiation', 'Won', 'Lost'])
  FROM companies;
