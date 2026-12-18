//! Typed catalog of permission keys.
//!
//! Every permission the backend checks is a `Permission` constant defined
//! here, so a typo is a compile error rather than a silently-denied request.
//! The same list is seeded into the `permissions` table by migration; the
//! integration test `catalog_matches_database` keeps the two in lock-step.

use serde::Serialize;
use utoipa::ToSchema;

/// The ten verbs a permission can grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    View,
    Create,
    Edit,
    Delete,
    Approve,
    Export,
    Assign,
    Share,
    Manage,
    Configure,
}

impl Action {
    pub const fn as_str(self) -> &'static str {
        match self {
            Action::View => "view",
            Action::Create => "create",
            Action::Edit => "edit",
            Action::Delete => "delete",
            Action::Approve => "approve",
            Action::Export => "export",
            Action::Assign => "assign",
            Action::Share => "share",
            Action::Manage => "manage",
            Action::Configure => "configure",
        }
    }
}

/// A single permission definition (`<module>.<resource>.<action>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, ToSchema)]
pub struct Permission {
    pub key: &'static str,
    pub module: &'static str,
    pub resource: &'static str,
    pub action: Action,
    pub description: &'static str,
    /// Sensitive permissions are highlighted in the role editor and every
    /// grant/revoke of them is audited with elevated severity.
    pub is_sensitive: bool,
}

macro_rules! permissions {
    ($( $ident:ident = ($module:literal, $resource:literal, $action:ident, $desc:literal, $sensitive:literal) ),+ $(,)?) => {
        $(
            pub const $ident: Permission = Permission {
                key: concat!($module, ".", $resource, ".", stringify!($action)),
                module: $module,
                resource: $resource,
                action: permissions!(@action $action),
                description: $desc,
                is_sensitive: $sensitive,
            };
        )+
        /// Every permission known to this build, in catalog order.
        pub const ALL: &[Permission] = &[$($ident),+];
    };
    (@action view) => { Action::View };
    (@action create) => { Action::Create };
    (@action edit) => { Action::Edit };
    (@action delete) => { Action::Delete };
    (@action approve) => { Action::Approve };
    (@action export) => { Action::Export };
    (@action assign) => { Action::Assign };
    (@action share) => { Action::Share };
    (@action manage) => { Action::Manage };
    (@action configure) => { Action::Configure };
}

permissions! {
    COMPANY_PROFILE_VIEW       = ("company", "profile",     view,      "View the company profile", false),
    COMPANY_PROFILE_EDIT       = ("company", "profile",     edit,      "Edit the company profile and branding", false),
    COMPANY_SETTINGS_CONFIGURE = ("company", "settings",    configure, "Configure company-wide settings", true),
    COMPANY_BRANCHES_VIEW      = ("company", "branches",    view,      "View branches and offices", false),
    COMPANY_BRANCHES_CREATE    = ("company", "branches",    create,    "Create branches", false),
    COMPANY_BRANCHES_EDIT      = ("company", "branches",    edit,      "Edit branches", false),
    COMPANY_BRANCHES_DELETE    = ("company", "branches",    delete,    "Delete branches", false),
    COMPANY_DEPARTMENTS_VIEW   = ("company", "departments", view,      "View departments", false),
    COMPANY_DEPARTMENTS_CREATE = ("company", "departments", create,    "Create departments", false),
    COMPANY_DEPARTMENTS_EDIT   = ("company", "departments", edit,      "Edit departments", false),
    COMPANY_DEPARTMENTS_DELETE = ("company", "departments", delete,    "Delete departments", false),
    COMPANY_MEMBERS_VIEW       = ("company", "members",     view,      "View company members", false),
    COMPANY_MEMBERS_CREATE     = ("company", "members",     create,    "Invite people to the company", false),
    COMPANY_MEMBERS_EDIT       = ("company", "members",     edit,      "Edit memberships (title, branch, manager)", false),
    COMPANY_MEMBERS_DELETE     = ("company", "members",     delete,    "Remove people from the company", true),
    COMPANY_MEMBERS_ASSIGN     = ("company", "members",     assign,    "Assign roles to members", true),
    COMPANY_ROLES_VIEW         = ("company", "roles",       view,      "View roles and their permissions", false),
    COMPANY_ROLES_CREATE       = ("company", "roles",       create,    "Create roles", true),
    COMPANY_ROLES_EDIT         = ("company", "roles",       edit,      "Edit role permissions", true),
    COMPANY_ROLES_DELETE       = ("company", "roles",       delete,    "Delete custom roles", true),
    AUDIT_LOGS_VIEW            = ("audit",   "logs",        view,      "View the audit log", true),
    AUDIT_LOGS_EXPORT          = ("audit",   "logs",        export,    "Export the audit log", true),
    HR_EMPLOYEES_VIEW          = ("hr",      "employees",   view,      "View employee profiles and emergency contacts", false),
    HR_EMPLOYEES_EDIT          = ("hr",      "employees",   edit,      "Edit employee profiles, employment type and shift", false),
    HR_SALARY_VIEW             = ("hr",      "salary",      view,      "See salaries and compensation history", true),
    HR_SALARY_EDIT             = ("hr",      "salary",      edit,      "Record salary changes", true),
    HR_ATTENDANCE_VIEW         = ("hr",      "attendance",  view,      "View attendance records", false),
    HR_ATTENDANCE_EDIT         = ("hr",      "attendance",  edit,      "Correct attendance records", true),
    HR_LEAVE_VIEW              = ("hr",      "leave",       view,      "View leave requests and balances", false),
    HR_LEAVE_APPROVE           = ("hr",      "leave",       approve,   "Approve or reject leave requests", false),
    HR_LEAVE_CONFIGURE         = ("hr",      "leave",       configure, "Configure leave types and allowances", true),
    HR_HOLIDAYS_MANAGE         = ("hr",      "holidays",    manage,    "Manage the holiday calendar", false),
    HR_SHIFTS_MANAGE           = ("hr",      "shifts",      manage,    "Manage work shifts", false),
    CRM_LEADS_VIEW             = ("crm",     "leads",       view,      "View leads and their timeline", false),
    CRM_LEADS_CREATE           = ("crm",     "leads",       create,    "Create leads", false),
    CRM_LEADS_EDIT             = ("crm",     "leads",       edit,      "Edit leads, change status and convert them", false),
    CRM_LEADS_DELETE           = ("crm",     "leads",       delete,    "Delete leads", true),
    CRM_LEADS_ASSIGN           = ("crm",     "leads",       assign,    "Assign leads to people", false),
    CRM_CUSTOMERS_VIEW         = ("crm",     "customers",   view,      "View customers, contacts and their timeline", false),
    CRM_CUSTOMERS_CREATE       = ("crm",     "customers",   create,    "Create customers", false),
    CRM_CUSTOMERS_EDIT         = ("crm",     "customers",   edit,      "Edit customers, contacts and addresses", false),
    CRM_CUSTOMERS_DELETE       = ("crm",     "customers",   delete,    "Delete customers", true),
    CRM_CUSTOMERS_ASSIGN       = ("crm",     "customers",   assign,    "Change the owner of customers", false),
    CRM_SOURCES_MANAGE         = ("crm",     "sources",     manage,    "Manage lead sources", false),
    CRM_SEGMENTS_MANAGE        = ("crm",     "segments",    manage,    "Create and edit shared customer segments", false),
    SALES_OPPORTUNITIES_VIEW   = ("sales",   "opportunities", view,    "View opportunities and the pipeline board", false),
    SALES_OPPORTUNITIES_CREATE = ("sales",   "opportunities", create,  "Create opportunities", false),
    SALES_OPPORTUNITIES_EDIT   = ("sales",   "opportunities", edit,    "Edit opportunities and move them between stages", false),
    SALES_OPPORTUNITIES_DELETE = ("sales",   "opportunities", delete,  "Delete opportunities", true),
    SALES_OPPORTUNITIES_ASSIGN = ("sales",   "opportunities", assign,  "Change the owner of opportunities", false),
    SALES_QUOTES_VIEW          = ("sales",   "quotes",      view,      "View quotations", false),
    SALES_QUOTES_CREATE        = ("sales",   "quotes",      create,    "Create quotations", false),
    SALES_QUOTES_EDIT          = ("sales",   "quotes",      edit,      "Edit, send and record answers to quotations", false),
    SALES_QUOTES_DELETE        = ("sales",   "quotes",      delete,    "Delete draft quotations", true),
    SALES_ORDERS_VIEW          = ("sales",   "orders",      view,      "View sales orders", false),
    SALES_ORDERS_CREATE        = ("sales",   "orders",      create,    "Create sales orders and convert quotations", false),
    SALES_ORDERS_EDIT          = ("sales",   "orders",      edit,      "Edit, fulfil and cancel sales orders", false),
    SALES_PIPELINES_MANAGE     = ("sales",   "pipelines",   manage,    "Manage pipelines and their stages", false),
    SALES_TARGETS_VIEW         = ("sales",   "targets",     view,      "View sales targets, achievement and commission", false),
    SALES_TARGETS_MANAGE       = ("sales",   "targets",     manage,    "Set sales targets and commission rates", true),
    WORK_PROJECTS_VIEW         = ("work",    "projects",    view,      "View projects", false),
    WORK_PROJECTS_CREATE       = ("work",    "projects",    create,    "Create projects", false),
    WORK_PROJECTS_EDIT         = ("work",    "projects",    edit,      "Edit projects, members and milestones", false),
    WORK_PROJECTS_DELETE       = ("work",    "projects",    delete,    "Delete projects", true),
    WORK_TASKS_VIEW            = ("work",    "tasks",       view,      "View tasks", false),
    WORK_TASKS_CREATE          = ("work",    "tasks",       create,    "Create tasks", false),
    WORK_TASKS_EDIT            = ("work",    "tasks",       edit,      "Edit tasks, move them on the board and log time", false),
    WORK_TASKS_DELETE          = ("work",    "tasks",       delete,    "Delete tasks", true),
    WORK_TASKS_ASSIGN          = ("work",    "tasks",       assign,    "Assign tasks to other people", false),
    WORK_TIME_VIEW             = ("work",    "time",        view,      "View time logged by other people", false),
    CUSTOM_MODULES_MANAGE      = ("custom",  "modules",     manage,    "Build modules: fields, forms and settings", true),
    CUSTOM_RECORDS_VIEW        = ("custom",  "records",     view,      "View records in custom modules", false),
    CUSTOM_RECORDS_CREATE      = ("custom",  "records",     create,    "Create records in custom modules", false),
    CUSTOM_RECORDS_EDIT        = ("custom",  "records",     edit,      "Edit records in custom modules", false),
    CUSTOM_RECORDS_DELETE      = ("custom",  "records",     delete,    "Delete records in custom modules", true),
    CUSTOM_VIEWS_SHARE         = ("custom",  "views",       share,     "Share saved views with everyone in the company", false),
    AUTOMATION_WORKFLOWS_VIEW  = ("automation", "workflows", view,    "See workflows and their run history", false),
    AUTOMATION_WORKFLOWS_MANAGE = ("automation", "workflows", manage, "Build, publish, pause and retry workflows", true),
    ANALYTICS_DASHBOARDS_VIEW  = ("analytics", "dashboards", view,   "Use dashboards and build private ones", false),
    ANALYTICS_DASHBOARDS_SHARE = ("analytics", "dashboards", share,  "Publish dashboards to the whole company", false),
    AI_ASSISTANT_VIEW          = ("ai", "assistant", view,           "Ask the AI assistant about data you can already see", false),
    DOCUMENTS_FILES_VIEW       = ("documents", "files", view,       "View documents in the company library", false),
    DOCUMENTS_FILES_CREATE     = ("documents", "files", create,     "Upload documents and new versions", false),
    DOCUMENTS_FILES_EDIT       = ("documents", "files", edit,       "Rename documents and change their category or expiry", false),
    DOCUMENTS_FILES_DELETE     = ("documents", "files", delete,     "Delete documents", false),
    INTEGRATIONS_API_KEYS_CREATE = ("integrations", "api_keys", create, "Create personal API keys", true),
    INTEGRATIONS_API_KEYS_MANAGE = ("integrations", "api_keys", manage, "See and revoke everyone's API keys", true),
    INTEGRATIONS_WEBHOOKS_MANAGE = ("integrations", "webhooks", manage, "Manage webhooks that send company data to other systems", true),
    INTEGRATIONS_PROVIDERS_CONFIGURE = ("integrations", "providers", configure, "Connect SMS and WhatsApp providers", true),
    INTEGRATIONS_MESSAGES_CREATE = ("integrations", "messages", create, "Send SMS and WhatsApp messages to leads and customers", false),
    CRM_IMPORTS_CREATE         = ("crm", "imports", create,         "Import leads and customers from CSV or Excel files", false),
    CRM_LEADS_EXPORT           = ("crm", "leads", export,           "Export leads to CSV", true),
    CRM_CUSTOMERS_EXPORT       = ("crm", "customers", export,       "Export customers to CSV", true),
}

/// Look up a permission by its key.
pub fn find(key: &str) -> Option<&'static Permission> {
    ALL.iter().find(|p| p.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn keys_are_unique_and_well_formed() {
        let mut seen = HashSet::new();
        for p in ALL {
            assert!(seen.insert(p.key), "duplicate key {}", p.key);
            assert_eq!(p.key, format!("{}.{}.{}", p.module, p.resource, p.action.as_str()));
            assert!(p.key.chars().all(|c| c.is_ascii_lowercase() || c == '.' || c == '_'));
        }
    }

    #[test]
    fn find_returns_known_keys_only() {
        assert_eq!(find("company.branches.view"), Some(&COMPANY_BRANCHES_VIEW));
        assert!(find("company.branches.fly").is_none());
    }
}
