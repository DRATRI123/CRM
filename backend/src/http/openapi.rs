//! OpenAPI 3.1 document generated from handler annotations.

use axum::Json;
use utoipa::OpenApi;

use crate::{
    authz::{Coverage, Scope, catalog},
    error::{ErrorBody, ErrorEnvelope},
};

use super::{health, meta};
use crate::analytics::{self as an, catalog as an_cat, dashboards as dash, forecast as fc};
use crate::assistant as ai;
use crate::auth::{account, mfa, routes as auth_routes, session};
use crate::automation::{self, approvals, runs as wf_runs, workflows as wf};
use crate::company::{audit_log, branches, departments, invitations, members, profile, provision, roles};
use crate::crm::{self as crm_mod, activities, customers, leads, segments, sources};
use crate::custom::{
    self as custom_mod, entity as custom_entity, fields as custom_fields, modules as custom_modules,
    records as custom_records, views as custom_views,
};
use crate::hr::{attendance, compensation, holidays, leave, profiles as hr_profiles, shifts};
use crate::sales::{self as sales_mod, lines as sales_lines, opportunities, orders, pipelines, quotations, targets};
use crate::work::{self as work_mod, projects as work_projects, tasks as work_tasks, time as work_time};
use utoipa::{
    Modify,
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
};

struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).bearer_format("JWT").build()),
        );
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "CRM Platform API",
        description = "Multi-company CRM & business management platform. \
            Tenant-scoped endpoints require the `X-Company-Id` header. \
            Errors use the envelope `{\"error\":{\"code\",\"message\",\"details\",\"request_id\"}}`.",
    ),
    modifiers(&BearerAuth),
    paths(
        health::live, health::ready, meta::meta, meta::permissions,
        auth_routes::register, auth_routes::login, auth_routes::login_mfa, auth_routes::refresh,
        auth_routes::logout, auth_routes::forgot_password, auth_routes::reset_password,
        crate::auth::google::providers, crate::auth::google::start, crate::auth::google::callback,
        mfa::setup, mfa::confirm, mfa::disable, mfa::regenerate_recovery_codes,
        account::me, account::update_me, account::change_password, account::list_sessions,
        account::revoke_session, account::revoke_other_sessions, account::login_history,
        provision::create, provision::owner_overview, provision::my_access, profile::get, profile::update,
        branches::list, branches::create, branches::update, branches::delete,
        departments::list, departments::create, departments::update, departments::delete,
        members::list, members::update, members::remove, members::set_roles, roles::list,
        roles::get, roles::create, roles::update, roles::delete,
        hr_profiles::get, hr_profiles::update, compensation::list, compensation::create,
        shifts::list, shifts::create, shifts::update, shifts::delete, holidays::list, holidays::create, holidays::delete,
        attendance::today, attendance::check_in, attendance::check_out, attendance::list, attendance::correct,
        attendance::summary, leave::list_types, leave::create_type, leave::update_type, leave::balances,
        leave::list_requests, leave::create_request, leave::decide, leave::cancel,
        invitations::list, invitations::create, invitations::revoke, invitations::preview, invitations::accept,
        audit_log::list,
        sources::list, sources::create, sources::update, sources::delete,
        leads::list, leads::get, leads::create, leads::update, leads::assign, leads::delete, leads::convert,
        customers::list, customers::get, customers::create, customers::update, customers::assign, customers::delete,
        customers::add_contact, customers::update_contact, customers::delete_contact,
        customers::add_address, customers::update_address, customers::delete_address,
        segments::list, segments::create, segments::update, segments::delete,
        crm_mod::summary, crm_mod::tags, crm_mod::duplicates,
        activities::timeline, activities::create, activities::update, activities::delete,
        sales_mod::summary, pipelines::list, pipelines::create, pipelines::update, pipelines::delete,
        pipelines::add_stage, pipelines::update_stage, pipelines::delete_stage, pipelines::reorder,
        opportunities::list, opportunities::board, opportunities::get, opportunities::create, opportunities::update,
        opportunities::move_card, opportunities::assign, opportunities::delete,
        quotations::list, quotations::get, quotations::create, quotations::update, quotations::set_status,
        quotations::convert, quotations::delete,
        orders::list, orders::get, orders::create, orders::update, orders::set_status,
        targets::list, targets::create, targets::update, targets::delete,
        work_mod::summary, work_projects::list, work_projects::get, work_projects::create, work_projects::update,
        work_projects::delete, work_projects::add_member_route, work_projects::remove_member,
        work_projects::create_milestone, work_projects::update_milestone, work_projects::delete_milestone,
        work_projects::timeline,
        work_tasks::list, work_tasks::board, work_tasks::get, work_tasks::create, work_tasks::update,
        work_tasks::move_card, work_tasks::assign, work_tasks::delete, work_tasks::add_dependency,
        work_tasks::remove_dependency, work_tasks::add_checklist_item, work_tasks::update_checklist_item,
        work_tasks::delete_checklist_item, work_tasks::add_comment, work_tasks::delete_comment,
        work_time::current, work_time::start, work_time::stop, work_time::create, work_time::update,
        work_time::delete, work_time::list,
        custom_modules::list, custom_modules::get, custom_modules::create, custom_modules::update,
        custom_modules::delete, custom_fields::create, custom_fields::update, custom_fields::archive,
        custom_fields::restore, custom_fields::delete, custom_fields::reorder, custom_records::list,
        custom_records::get, custom_records::create, custom_records::update, custom_records::delete,
        custom_views::list, custom_views::create, custom_views::update, custom_views::delete,
        custom_entity::fields,
        wf::list, wf::get, wf::create, wf::update, wf::publish, wf::activate, wf::delete, wf::test, wf::runs,
        wf_runs::get, wf_runs::retry, wf_runs::cancel,
        approvals::list, approvals::count, approvals::get, approvals::decide,
        an::catalog_list, an::query, an::drill, an::export, fc::forecast,
        dash::list, dash::get, dash::create, dash::update, dash::delete, dash::set_home, dash::home,
        dash::add_widget, dash::update_widget, dash::delete_widget, dash::layout,
        ai::status, ai::list, ai::get, ai::rename, ai::delete, ai::ask,
        crate::server_settings::get_settings, crate::server_settings::put_section,
        crate::server_settings::delete_section, crate::server_settings::test_email,
    ),
    components(schemas(
        ErrorEnvelope, ErrorBody, health::HealthStatus, meta::Meta, meta::PermissionList,
        catalog::Permission, catalog::Action, Scope, Coverage,
        auth_routes::RegisterRequest, auth_routes::LoginRequest, auth_routes::MfaLoginRequest,
        auth_routes::LoginResponse, crate::auth::google::AuthProviders, auth_routes::ForgotPasswordRequest, auth_routes::ResetPasswordRequest,
        session::AccessToken, mfa::TotpEnrollment, mfa::CodeRequest, mfa::RecoveryCodes, mfa::ReauthRequest,
        mfa::PasswordRequest, account::UserProfile, account::MembershipSummary, account::Me, account::UpdateProfile,
        account::ChangePassword, account::SessionInfo, account::SessionList, account::RevokedCount,
        account::LoginEvent, account::LoginEventList,
        provision::CreateCompany, provision::CreatedCompany, provision::OwnedCompany, provision::MyAccess,
        provision::PermissionAccess, profile::CompanyProfile, profile::UpdateCompany,
        branches::Branch, branches::BranchInput, departments::Department, departments::DepartmentInput,
        members::Member, members::RoleAssignment, members::UpdateMember, members::SetRoles, roles::Role,
        roles::RoleGrant, roles::RoleDetail, roles::CreateRole, roles::UpdateRole,
        hr_profiles::EmployeeProfile, hr_profiles::EmergencyContact, hr_profiles::UpdateProfile,
        compensation::Compensation, compensation::RecordCompensation, shifts::Shift, shifts::CreateShift,
        shifts::UpdateShift, holidays::Holiday, holidays::CreateHoliday, attendance::AttendanceRecord,
        attendance::Today, attendance::ShiftSummary, attendance::CorrectAttendance, attendance::MonthSummary,
        leave::LeaveType, leave::CreateLeaveType, leave::UpdateLeaveType, leave::LeaveBalance,
        leave::LeaveRequest, leave::CreateLeaveRequest, leave::Decision, leave::CancelRequest,
        invitations::Invitation, invitations::CreateInvitation, invitations::InvitationPreview,
        invitations::AcceptInvitation, invitations::Accepted, audit_log::AuditEntry,
        sources::LeadSource, sources::SourceInput, leads::Lead, leads::LeadPage, leads::CreateLead,
        leads::UpdateLead, leads::AssignLead, leads::ConvertLead, leads::Converted,
        customers::Customer, customers::CustomerPage, customers::CustomerDetail, customers::Contact,
        customers::CustomerAddress, customers::LeadRef, customers::CreateCustomer, customers::UpdateCustomer,
        customers::AssignCustomer, customers::ContactInput, customers::AddressInput,
        segments::Segment, segments::SegmentInput, segments::Criteria,
        crm_mod::Duplicate, crm_mod::CrmSummary, crm_mod::StatusCount,
        activities::Activity, activities::LogActivity, activities::EditActivity,
        sales_mod::SalesSummary, sales_mod::ClosingSoon, pipelines::Pipeline, pipelines::Stage,
        pipelines::StageInput, pipelines::CreatePipeline, pipelines::UpdatePipeline, pipelines::UpdateStage,
        pipelines::StageOrder, opportunities::Opportunity, opportunities::OpportunityPage, opportunities::Board,
        opportunities::BoardColumn, opportunities::CreateOpportunity, opportunities::UpdateOpportunity,
        opportunities::MoveOpportunity, opportunities::AssignOpportunity, sales_lines::Line, sales_lines::LineInput,
        quotations::Quotation, quotations::QuotationDetail, quotations::QuotationPage, quotations::CreateQuotation,
        quotations::UpdateQuotation, quotations::QuotationStatus, quotations::ConvertQuotation,
        quotations::OrderCreated, orders::SalesOrder, orders::SalesOrderDetail, orders::SalesOrderPage,
        orders::CreateOrder, orders::UpdateOrder, orders::OrderStatus, targets::SalesTarget, targets::TargetList,
        targets::CreateTarget, targets::UpdateTarget,
        work_mod::WorkSummary, work_mod::UpcomingTask, work_mod::Recurrence,
        work_projects::Project, work_projects::ProjectPage, work_projects::ProjectDetail, work_projects::ProjectMember,
        work_projects::Milestone, work_projects::CreateProject, work_projects::UpdateProject, work_projects::AddMember,
        work_projects::CreateMilestone, work_projects::UpdateMilestone, work_projects::TimelineTask,
        work_projects::Dependency, work_projects::Timeline,
        work_tasks::Task, work_tasks::TaskPage, work_tasks::TaskColumn, work_tasks::TaskBoard, work_tasks::TaskLink,
        work_tasks::ChecklistItem, work_tasks::Comment, work_tasks::TaskDetail, work_tasks::CreateTask,
        work_tasks::UpdateTask, work_tasks::TaskSaved, work_tasks::MoveTask, work_tasks::MovedTask,
        work_tasks::AssignTask, work_tasks::AddDependency, work_tasks::NewChecklistItem,
        work_tasks::UpdateChecklistItem, work_tasks::NewComment,
        work_time::TimeEntry, work_time::StartTimer, work_time::CreateTimeEntry, work_time::UpdateTimeEntry,
        work_time::TimeSheet,
        custom_mod::Choice, custom_mod::Condition, custom_mod::FieldOptions, custom_mod::Field, custom_mod::Module,
        custom_mod::LayoutSection, custom_modules::ModuleList, custom_modules::ModuleDetail,
        custom_modules::CreateModule, custom_modules::UpdateModule, custom_fields::CreateField,
        custom_fields::UpdateField, custom_fields::ReorderFields, custom_records::Record, custom_records::RecordPage,
        custom_records::RefLabel, custom_records::RecordDetail, custom_records::RelatedGroup,
        custom_records::RelatedItem, custom_records::CreateRecord, custom_records::UpdateRecord,
        custom_views::View, custom_views::ViewList, custom_views::ViewInput, custom_views::UpdateView,
        custom_views::ViewConfig, custom_views::SortSpec, custom_views::FormatRule,
        custom_entity::EntityFields, custom_entity::EntitySummary,
        automation::Definition, automation::Trigger, automation::Conditions, automation::Step,
        wf::Workflow, wf::WorkflowList, wf::WorkflowDetail, wf::VersionInfo, wf::Catalog, wf::EntityCatalog,
        wf::CreateWorkflow, wf::UpdateWorkflow, wf::VersionRef, wf::SetActive, wf::TestRun, wf::TestResult,
        wf::Run, wf::RunPage, wf_runs::RunDetail, wf_runs::StepLog,
        approvals::Approval, approvals::Approver, approvals::ApprovalPage, approvals::Decide, approvals::ApprovalCount,
        an::Spec, an::RangeSpec, an::Filter, an::Point, an::QueryResult, an::DrillRequest, an::DrillRow,
        an::DrillPage, an::ExportRequest, an_cat::Kind, an_cat::DimKind, an_cat::SourceInfo, an_cat::MeasureInfo,
        an_cat::DimInfo, fc::ForecastRequest, fc::ForecastPoint, fc::Forecast,
        dash::Dashboard, dash::Widget, dash::DashboardDetail, dash::TemplateInfo, dash::DashboardList,
        dash::CreateDashboard, dash::UpdateDashboard, dash::WidgetInput, dash::UpdateWidget, dash::LayoutItem,
        dash::Layout,
        ai::Conversation, ai::Message, ai::ConversationDetail, ai::Status, ai::AskRequest, ai::AskResponse,
        ai::RenameRequest,
        crate::server_settings::ServerSettingsView, crate::server_settings::EmailSettings,
        crate::server_settings::GoogleSettings, crate::server_settings::AiSettings,
        crate::server_settings::EmailInput, crate::server_settings::GoogleInput, crate::server_settings::AiInput,
        crate::server_settings::TestEmail,
    )),
    tags(
        (name = "health", description = "Probes for orchestrators"),
        (name = "meta", description = "Service metadata"),
        (name = "auth", description = "Sign-up, sign-in, sessions, MFA, password reset"),
        (name = "account", description = "The signed-in user's own account"),
        (name = "companies", description = "Creating companies, the active company and the owner overview"),
        (name = "organisation", description = "Branches, departments, members, roles, invitations, audit log"),
        (name = "hr", description = "Employee profiles, compensation, shifts, holidays, attendance and leave"),
        (name = "crm", description = "Leads, customers, contacts, addresses, the activity timeline and segments"),
        (name = "sales", description = "Pipelines, opportunities, quotations, sales orders and targets"),
        (name = "work", description = "Projects, milestones, tasks, dependencies, checklists, comments and time tracking"),
        (name = "custom", description = "No-code modules: fields, forms, records and saved views"),
        (name = "automation", description = "Workflows: triggers, conditions, steps, versions and run logs"),
        (name = "analytics", description = "Widget queries, drill-down, exports, forecasts and dashboards"),
        (name = "assistant", description = "Private AI conversations; answers use only data the asker can already see"),
        (name = "server", description = "Server-wide settings the platform administrator changes in the app: email, Google sign-in, AI key"),
    )
)]
pub struct ApiDoc;

pub async fn spec() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
