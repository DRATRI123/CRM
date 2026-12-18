//! The analytics catalog: every source, measure, dimension and date field a
//! widget can use. SQL fragments live only here; requests pick catalog keys,
//! and every value they carry is bound as a parameter.
//!
//! Fixed parameters in every fragment: `$1` scope filter of the source's view
//! permission, `$2` company time zone, `$3` caller's user id, `$4` company
//! today, `$5` company currency.

use serde::Serialize;
use utoipa::ToSchema;

use crate::authz::{
    Permission,
    catalog::{
        CRM_CUSTOMERS_VIEW, CRM_LEADS_VIEW, HR_LEAVE_VIEW, SALES_OPPORTUNITIES_VIEW, SALES_ORDERS_VIEW,
        SALES_QUOTES_VIEW, WORK_TASKS_VIEW,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Count,
    Money,
    Number,
    Percent,
}

pub struct Measure {
    pub key: &'static str,
    /// Aggregate expression over alias `a`.
    pub sql: &'static str,
    pub kind: Kind,
    /// Buckets add up to the total (sums and counts; not averages or rates).
    pub additive: bool,
    /// Per-record value shown when drilling down (None: the record counts as one).
    pub row: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DimKind {
    /// A fixed set of values, translated by the client.
    Enum,
    /// A reference to a person or record, labelled by name.
    Ref,
    /// Free text values.
    Text,
}

pub struct Dim {
    pub key: &'static str,
    /// Text expression identifying the bucket (NULL = none).
    pub key_sql: &'static str,
    /// Display label (defaults to the key).
    pub label_sql: Option<&'static str>,
    pub join: &'static str,
    /// Aggregate ordering expression; None orders by value, largest first.
    pub order: Option<&'static str>,
    pub kind: DimKind,
    /// Values of an enum dimension, in their natural order.
    pub values: &'static [&'static str],
    /// The bucket key may be "me" (the caller's user id).
    pub person: bool,
}

pub struct DateField {
    pub key: &'static str,
    /// Expression giving the record's local date.
    pub sql: &'static str,
}

pub struct Source {
    pub key: &'static str,
    pub permission: &'static Permission,
    /// `FROM` item with alias `a`, plus always-needed joins.
    pub from: &'static str,
    /// Live-record condition.
    pub base: &'static str,
    /// Scope predicate using `$1` (and `$3` for involvement).
    pub scope: &'static str,
    /// Currency column: money measures only count rows in the company currency.
    pub currency: Option<&'static str>,
    /// Record title and owner/person for drill-down rows.
    pub title: &'static str,
    pub person: &'static str,
    /// Record type for links (`lead`, `customer`, …).
    pub record: &'static str,
    pub measures: &'static [Measure],
    pub dims: &'static [Dim],
    pub dates: &'static [DateField],
}

impl Source {
    pub fn measure(&self, key: &str) -> Option<&'static Measure> {
        self.measures.iter().find(|m| m.key == key)
    }
    pub fn dim(&self, key: &str) -> Option<&'static Dim> {
        self.dims.iter().find(|d| d.key == key)
    }
    pub fn date(&self, key: &str) -> Option<&'static DateField> {
        self.dates.iter().find(|d| d.key == key)
    }
}

pub fn source(key: &str) -> Option<&'static Source> {
    SOURCES.iter().find(|s| s.key == key)
}

const fn count() -> Measure {
    Measure { key: "count", sql: "count(*)", kind: Kind::Count, additive: true, row: None }
}

const fn dim(key: &'static str, key_sql: &'static str, kind: DimKind) -> Dim {
    Dim { key, key_sql, label_sql: None, join: "", order: None, kind, values: &[], person: false }
}

const fn enum_dim(key: &'static str, key_sql: &'static str, values: &'static [&'static str]) -> Dim {
    Dim { key, key_sql, label_sql: None, join: "", order: None, kind: DimKind::Enum, values, person: false }
}

const fn person(key: &'static str, key_sql: &'static str, join: &'static str, label: &'static str) -> Dim {
    Dim { key, key_sql, label_sql: Some(label), join, order: None, kind: DimKind::Ref, values: &[], person: true }
}

const fn reference(key: &'static str, key_sql: &'static str, join: &'static str, label: &'static str) -> Dim {
    Dim { key, key_sql, label_sql: Some(label), join, order: None, kind: DimKind::Ref, values: &[], person: false }
}

const OWNER: Dim = person(
    "owner",
    "a.owner_user_id::text",
    "LEFT JOIN users ow ON ow.id = a.owner_user_id",
    "coalesce(ow.display_name, ow.full_name)",
);
const BRANCH: Dim = reference("branch", "a.branch_id::text", "LEFT JOIN branches br ON br.id = a.branch_id", "br.name");
const DEPARTMENT: Dim =
    reference("department", "a.department_id::text", "LEFT JOIN departments dp ON dp.id = a.department_id", "dp.name");
const CUSTOMER: Dim =
    reference("customer", "a.customer_id::text", "LEFT JOIN customers cu ON cu.id = a.customer_id", "cu.display_name");
const LEAD_SOURCE: Dim =
    reference("source", "a.source_id::text", "LEFT JOIN lead_sources ls ON ls.id = a.source_id", "ls.name");

const SCOPED: &str = "app_scope_permits($1, a.owner_user_id, a.branch_id, a.department_id)";
const OWNER_NAME: &str = "(SELECT coalesce(display_name, full_name) FROM users WHERE id = a.owner_user_id)";

pub static SOURCES: &[Source] = &[
    Source {
        key: "leads",
        permission: &CRM_LEADS_VIEW,
        from: "leads a",
        base: "a.deleted_at IS NULL",
        scope: SCOPED,
        currency: Some("a.currency"),
        title: "a.full_name",
        person: OWNER_NAME,
        record: "lead",
        measures: &[
            count(),
            Measure {
                key: "value",
                sql: "coalesce(sum(a.estimated_value), 0)::numeric(16,2)",
                kind: Kind::Money,
                additive: true,
                row: Some("a.estimated_value::numeric(16,2)"),
            },
            Measure {
                key: "conversion_rate",
                sql: "round(100.0 * count(*) FILTER (WHERE a.status = 'converted') / nullif(count(*), 0), 1)",
                kind: Kind::Percent,
                additive: false,
                row: None,
            },
        ],
        dims: &[
            enum_dim("status", "a.status", &["new", "contacted", "qualified", "unqualified", "lost", "converted"]),
            LEAD_SOURCE,
            OWNER,
            BRANCH,
            DEPARTMENT,
        ],
        dates: &[
            DateField { key: "created", sql: "(a.created_at AT TIME ZONE $2)::date" },
            DateField { key: "converted", sql: "(a.converted_at AT TIME ZONE $2)::date" },
        ],
    },
    Source {
        key: "customers",
        permission: &CRM_CUSTOMERS_VIEW,
        from: "customers a",
        base: "a.deleted_at IS NULL",
        scope: SCOPED,
        currency: None,
        title: "a.display_name",
        person: OWNER_NAME,
        record: "customer",
        measures: &[count()],
        dims: &[
            enum_dim("status", "a.status", &["active", "inactive"]),
            enum_dim("kind", "a.kind", &["individual", "business"]),
            dim("industry", "nullif(a.industry, '')", DimKind::Text),
            LEAD_SOURCE,
            OWNER,
            BRANCH,
        ],
        dates: &[DateField { key: "created", sql: "(a.created_at AT TIME ZONE $2)::date" }],
    },
    Source {
        key: "opportunities",
        permission: &SALES_OPPORTUNITIES_VIEW,
        from: "opportunities a",
        base: "a.deleted_at IS NULL",
        scope: SCOPED,
        currency: Some("a.currency"),
        title: "a.title",
        person: OWNER_NAME,
        record: "opportunity",
        measures: &[
            count(),
            Measure {
                key: "amount",
                sql: "coalesce(sum(a.amount), 0)::numeric(16,2)",
                kind: Kind::Money,
                additive: true,
                row: Some("a.amount::numeric(16,2)"),
            },
            Measure {
                key: "weighted",
                sql: "coalesce(sum(round(a.amount * a.probability / 100.0, 2)), 0)::numeric(16,2)",
                kind: Kind::Money,
                additive: true,
                row: Some("round(a.amount * a.probability / 100.0, 2)::numeric(16,2)"),
            },
            Measure {
                key: "average",
                sql: "round(avg(a.amount), 2)",
                kind: Kind::Money,
                additive: false,
                row: Some("a.amount::numeric(16,2)"),
            },
            Measure {
                key: "win_rate",
                sql: "round(100.0 * count(*) FILTER (WHERE a.status = 'won')
                       / nullif(count(*) FILTER (WHERE a.status IN ('won', 'lost')), 0), 1)",
                kind: Kind::Percent,
                additive: false,
                row: None,
            },
        ],
        dims: &[
            enum_dim("status", "a.status", &["open", "won", "lost"]),
            Dim {
                key: "stage",
                key_sql: "a.stage_id::text",
                label_sql: Some("st.name"),
                join: "LEFT JOIN pipeline_stages st ON st.id = a.stage_id",
                order: Some("min(st.sort_order)"),
                kind: DimKind::Ref,
                values: &[],
                person: false,
            },
            reference("pipeline", "a.pipeline_id::text", "LEFT JOIN pipelines pl ON pl.id = a.pipeline_id", "pl.name"),
            OWNER,
            CUSTOMER,
            BRANCH,
            DEPARTMENT,
        ],
        dates: &[
            DateField { key: "created", sql: "(a.created_at AT TIME ZONE $2)::date" },
            DateField { key: "closed", sql: "(a.closed_at AT TIME ZONE $2)::date" },
            DateField { key: "expected_close", sql: "a.expected_close_date" },
        ],
    },
    Source {
        key: "quotations",
        permission: &SALES_QUOTES_VIEW,
        from: "quotations a",
        base: "a.deleted_at IS NULL",
        scope: SCOPED,
        currency: Some("a.currency"),
        title: "a.number",
        person: OWNER_NAME,
        record: "quotation",
        measures: &[
            count(),
            Measure {
                key: "total",
                sql: "coalesce(sum(a.total), 0)::numeric(16,2)",
                kind: Kind::Money,
                additive: true,
                row: Some("a.total::numeric(16,2)"),
            },
            Measure {
                key: "acceptance_rate",
                sql: "round(100.0 * count(*) FILTER (WHERE a.status = 'accepted')
                       / nullif(count(*) FILTER (WHERE a.status IN ('accepted', 'declined')), 0), 1)",
                kind: Kind::Percent,
                additive: false,
                row: None,
            },
        ],
        dims: &[enum_dim("status", "a.status", &["draft", "sent", "accepted", "declined"]), OWNER, CUSTOMER, BRANCH],
        dates: &[
            DateField { key: "issued", sql: "a.issue_date" },
            DateField { key: "decided", sql: "(a.decided_at AT TIME ZONE $2)::date" },
        ],
    },
    Source {
        key: "orders",
        permission: &SALES_ORDERS_VIEW,
        from: "sales_orders a",
        base: "true",
        scope: SCOPED,
        currency: Some("a.currency"),
        title: "a.number",
        person: OWNER_NAME,
        record: "order",
        measures: &[
            count(),
            Measure {
                key: "total",
                sql: "coalesce(sum(a.total), 0)::numeric(16,2)",
                kind: Kind::Money,
                additive: true,
                row: Some("a.total::numeric(16,2)"),
            },
            Measure {
                key: "average",
                sql: "round(avg(a.total), 2)",
                kind: Kind::Money,
                additive: false,
                row: Some("a.total::numeric(16,2)"),
            },
        ],
        dims: &[enum_dim("status", "a.status", &["confirmed", "fulfilled", "cancelled"]), OWNER, CUSTOMER, BRANCH],
        dates: &[
            DateField { key: "ordered", sql: "a.order_date" },
            DateField { key: "fulfilled", sql: "(a.fulfilled_at AT TIME ZONE $2)::date" },
        ],
    },
    Source {
        key: "tasks",
        permission: &WORK_TASKS_VIEW,
        from: "tasks a",
        base: "a.deleted_at IS NULL",
        scope: "(app_scope_permits($1, a.assignee_user_id, a.branch_id, a.department_id) OR a.created_by = $3
                 OR (a.project_id IS NOT NULL AND EXISTS (SELECT 1 FROM project_members pm
                       WHERE pm.project_id = a.project_id AND pm.user_id = $3)))",
        currency: None,
        title: "a.title",
        person: "(SELECT coalesce(display_name, full_name) FROM users WHERE id = a.assignee_user_id)",
        record: "task",
        measures: &[
            count(),
            Measure {
                key: "estimate_hours",
                sql: "round(coalesce(sum(a.estimate_minutes), 0) / 60.0, 1)",
                kind: Kind::Number,
                additive: true,
                row: Some("round(a.estimate_minutes / 60.0, 1)"),
            },
            Measure {
                key: "completion_rate",
                sql: "round(100.0 * count(*) FILTER (WHERE a.status = 'done') / nullif(count(*), 0), 1)",
                kind: Kind::Percent,
                additive: false,
                row: None,
            },
        ],
        dims: &[
            enum_dim("status", "a.status", &["todo", "in_progress", "review", "done"]),
            Dim {
                key: "priority",
                key_sql: "a.priority",
                label_sql: None,
                join: "",
                order: Some("min(array_position(ARRAY['urgent','high','medium','low'], a.priority))"),
                kind: DimKind::Enum,
                values: &["urgent", "high", "medium", "low"],
                person: false,
            },
            Dim {
                key: "due_state",
                key_sql: "CASE WHEN a.status = 'done' THEN 'done' WHEN a.due_date IS NULL THEN 'no_date'
                               WHEN a.due_date < $4 THEN 'overdue' WHEN a.due_date = $4 THEN 'today'
                               WHEN a.due_date <= $4 + 7 THEN 'this_week' ELSE 'later' END",
                label_sql: None,
                join: "",
                order: Some(
                    "min(CASE WHEN a.status = 'done' THEN 6 WHEN a.due_date IS NULL THEN 5
                              WHEN a.due_date < $4 THEN 1 WHEN a.due_date = $4 THEN 2
                              WHEN a.due_date <= $4 + 7 THEN 3 ELSE 4 END)",
                ),
                kind: DimKind::Enum,
                values: &["overdue", "today", "this_week", "later", "no_date", "done"],
                person: false,
            },
            person(
                "assignee",
                "a.assignee_user_id::text",
                "LEFT JOIN users asg ON asg.id = a.assignee_user_id",
                "coalesce(asg.display_name, asg.full_name)",
            ),
            reference("project", "a.project_id::text", "LEFT JOIN projects pr ON pr.id = a.project_id", "pr.name"),
            BRANCH,
        ],
        dates: &[
            DateField { key: "created", sql: "(a.created_at AT TIME ZONE $2)::date" },
            DateField { key: "completed", sql: "(a.completed_at AT TIME ZONE $2)::date" },
            DateField { key: "due", sql: "a.due_date" },
        ],
    },
    Source {
        key: "leave",
        permission: &HR_LEAVE_VIEW,
        from: "leave_requests a JOIN company_memberships m ON m.id = a.membership_id",
        base: "true",
        scope: "app_scope_permits($1, m.user_id, m.branch_id, m.department_id)",
        currency: None,
        title: "(SELECT coalesce(display_name, full_name) FROM users WHERE id = m.user_id)",
        person: "(SELECT name FROM leave_types WHERE id = a.leave_type_id)",
        record: "leave",
        measures: &[
            count(),
            Measure {
                key: "days",
                sql: "coalesce(sum(a.days), 0)::numeric(10,1)",
                kind: Kind::Number,
                additive: true,
                row: Some("a.days::numeric(10,1)"),
            },
        ],
        dims: &[
            enum_dim("status", "a.status", &["pending", "approved", "rejected", "cancelled"]),
            reference(
                "type",
                "a.leave_type_id::text",
                "LEFT JOIN leave_types lt ON lt.id = a.leave_type_id",
                "lt.name",
            ),
            person(
                "person",
                "m.user_id::text",
                "LEFT JOIN users pu ON pu.id = m.user_id",
                "coalesce(pu.display_name, pu.full_name)",
            ),
            reference("branch", "m.branch_id::text", "LEFT JOIN branches br ON br.id = m.branch_id", "br.name"),
            reference(
                "department",
                "m.department_id::text",
                "LEFT JOIN departments dp ON dp.id = m.department_id",
                "dp.name",
            ),
        ],
        dates: &[
            DateField { key: "starts", sql: "a.start_date" },
            DateField { key: "requested", sql: "(a.created_at AT TIME ZONE $2)::date" },
        ],
    },
];

/// Catalog as the client sees it (only sources the caller may view).
#[derive(Debug, Serialize, ToSchema)]
pub struct SourceInfo {
    pub key: &'static str,
    pub record: &'static str,
    pub measures: Vec<MeasureInfo>,
    pub dims: Vec<DimInfo>,
    pub dates: Vec<&'static str>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MeasureInfo {
    pub key: &'static str,
    pub kind: Kind,
    pub additive: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DimInfo {
    pub key: &'static str,
    pub kind: DimKind,
    pub values: Vec<&'static str>,
    pub person: bool,
}

impl From<&'static Source> for SourceInfo {
    fn from(s: &'static Source) -> Self {
        SourceInfo {
            key: s.key,
            record: s.record,
            measures: s
                .measures
                .iter()
                .map(|m| MeasureInfo { key: m.key, kind: m.kind, additive: m.additive })
                .collect(),
            dims: s
                .dims
                .iter()
                .map(|d| DimInfo { key: d.key, kind: d.kind, values: d.values.to_vec(), person: d.person })
                .collect(),
            dates: s.dates.iter().map(|d| d.key).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_keys_are_unique_and_safe() {
        let mut seen = std::collections::HashSet::new();
        for s in SOURCES {
            assert!(seen.insert(s.key), "duplicate source {}", s.key);
            assert_eq!(s.measures[0].key, "count", "{} must start with count", s.key);
            for list in [
                s.measures.iter().map(|m| m.key).collect::<Vec<_>>(),
                s.dims.iter().map(|d| d.key).collect(),
                s.dates.iter().map(|d| d.key).collect(),
            ] {
                let unique: std::collections::HashSet<_> = list.iter().collect();
                assert_eq!(unique.len(), list.len(), "duplicate key in {}", s.key);
                assert!(list.iter().all(|k| k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')));
            }
            for m in s.measures {
                // Non-additive measures cannot be folded into "other" or totalled from drill rows.
                assert!(m.additive || m.key != "count");
            }
        }
    }
}
