-- =============================================================================
-- Tighten membership visibility inside a company.
--
-- The original policy let a user see their own memberships of *every*
-- company at all times (needed for the company switcher). Inside a company
-- context that leaked rows from other companies into queries that relied on
-- RLS for scoping: an owner of two companies could, for example, be counted
-- as "another owner" of the company they were stepping down from, and new
-- records could be placed in another company's branch.
--
-- Now: with a company in context, only that company's memberships are
-- visible. Without one (account pages, the company switcher), a user still
-- sees all of their own memberships.
-- =============================================================================

DROP POLICY memberships_visible ON company_memberships;
CREATE POLICY memberships_visible ON company_memberships FOR SELECT TO crm_app
    USING (
        company_id = app_current_company()
        OR (app_current_company() IS NULL AND user_id = app_current_user())
    );
