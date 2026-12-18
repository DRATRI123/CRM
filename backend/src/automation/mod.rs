//! Workflow automation (Phase 8a): when something happens to a record
//! (trigger), and the record matches (conditions), do these things (steps).
//!
//! Record handlers call [`emit`] inside their own transaction; matching
//! published workflows get a queued run holding a snapshot of the record, so
//! a run exists exactly when the change commits. The [`engine`] claims due
//! runs and executes their steps one transaction at a time, with retries,
//! waits and a log line per step. Changes made by a workflow do not trigger
//! other workflows, so automations cannot loop.

pub mod approvals;
pub mod engine;
pub mod runs;
pub mod workflows;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::invalid,
    company::CompanyCtx,
    custom::{Condition, OPS, compare},
    error::AppResult,
};

pub const ENTITIES: [&str; 4] = ["lead", "customer", "opportunity", "task"];

/// Events each record type raises.
pub fn events_of(entity: &str) -> &'static [&'static str] {
    match entity {
        "lead" => &["created", "updated", "status_changed", "assigned", "converted"],
        "customer" => &["created", "updated", "assigned"],
        "opportunity" => &["created", "updated", "stage_changed", "won", "lost", "assigned"],
        "task" => &["created", "updated", "completed", "assigned"],
        _ => &[],
    }
}

pub const STEP_TYPES: [&str; 8] =
    ["create_task", "set_fields", "assign_owner", "add_note", "send_email", "wait", "check", "request_approval"];
pub const MAX_STEPS: usize = 25;
pub const MAX_RULES: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct Trigger {
    /// `lead`, `customer`, `opportunity` or `task`.
    pub entity: String,
    /// See `events_of`: e.g. `created`, `updated`, `stage_changed`, `won`, `completed`.
    pub event: String,
    /// `updated` only: run only when this field changed (`status`, `custom.region`, …).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct Conditions {
    /// `all` (default) or `any`.
    #[serde(default = "all")]
    pub mode: String,
    #[serde(default)]
    pub rules: Vec<Condition>,
}

fn all() -> String {
    "all".into()
}

impl Default for Conditions {
    fn default() -> Self {
        Self { mode: all(), rules: Vec::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct Step {
    /// Stable id chosen by the builder (for logs and editing).
    pub id: String,
    /// One of `create_task`, `set_fields`, `assign_owner`, `add_note`, `send_email`, `wait`, `check`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Settings of the step; see the automation docs for each type.
    #[serde(default)]
    #[schema(value_type = Object)]
    pub config: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct Definition {
    pub trigger: Trigger,
    #[serde(default)]
    pub conditions: Conditions,
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// A value in the record snapshot by path (`status`, `custom.region`).
pub fn lookup<'a>(payload: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = payload;
    for part in path.split('.') {
        cur = cur.get(part)?;
    }
    if cur.is_null() { None } else { Some(cur) }
}

pub fn conditions_hold(c: &Conditions, payload: &Value) -> bool {
    let one = |r: &Condition| compare(lookup(payload, &r.field), &r.op, &r.value);
    if c.rules.is_empty() {
        return true;
    }
    if c.mode == "any" { c.rules.iter().any(one) } else { c.rules.iter().all(one) }
}

/// Replace `{{path}}` with values from the snapshot (missing → empty).
pub fn render(template: &str, payload: &Value) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = after[..end].trim();
        match lookup(payload, key) {
            Some(Value::String(s)) => out.push_str(s),
            Some(Value::Array(a)) => out.push_str(
                &a.iter()
                    .map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            Some(v) => out.push_str(&v.to_string()),
            None => {}
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn bad(field: &str, msg: &str) -> crate::error::AppError {
    invalid(field, msg)
}

fn str_of<'a>(cfg: &'a Value, key: &str) -> Option<&'a str> {
    cfg.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// Check a definition's shape; `publish` also requires at least one step and
/// checks every step's settings.
pub fn validate(def: &Definition, publish: bool) -> AppResult<()> {
    let t = &def.trigger;
    if !ENTITIES.contains(&t.entity.as_str()) {
        return Err(bad("trigger.entity", "must be lead, customer, opportunity or task"));
    }
    if !events_of(&t.entity).contains(&t.event.as_str()) {
        return Err(bad("trigger.event", "is not an event of this record type"));
    }
    if let Some(f) = &t.field {
        if t.event != "updated" {
            return Err(bad("trigger.field", "only applies to the updated event"));
        }
        if f.is_empty() || f.len() > 60 {
            return Err(bad("trigger.field", "must name a field"));
        }
    }
    if def.conditions.mode != "all" && def.conditions.mode != "any" {
        return Err(bad("conditions.mode", "must be all or any"));
    }
    if def.conditions.rules.len() > MAX_RULES {
        return Err(bad("conditions.rules", "use at most 20 conditions"));
    }
    for (i, r) in def.conditions.rules.iter().enumerate() {
        check_rule(&format!("conditions.rules.{i}"), r)?;
    }
    if def.steps.len() > MAX_STEPS {
        return Err(bad("steps", "use at most 25 steps"));
    }
    if publish && def.steps.is_empty() {
        return Err(bad("steps", "add at least one step"));
    }
    let mut ids = std::collections::HashSet::new();
    for (i, s) in def.steps.iter().enumerate() {
        let at = format!("steps.{i}");
        if s.id.is_empty() || s.id.len() > 40 || !ids.insert(s.id.clone()) {
            return Err(bad(&at, "needs a unique id"));
        }
        // Drafts may hold steps still being set up; publishing checks them fully.
        if publish {
            check_step(&at, &t.entity, s)?;
        } else if !STEP_TYPES.contains(&s.kind.as_str()) {
            return Err(bad(&at, "has an unknown step type"));
        } else if !s.config.is_object() && !s.config.is_null() {
            return Err(bad(&at, "settings must be an object"));
        }
    }
    Ok(())
}

fn check_rule(at: &str, r: &Condition) -> AppResult<()> {
    if r.field.is_empty() || r.field.len() > 60 {
        return Err(bad(at, "must name a field"));
    }
    if !OPS.contains(&r.op.as_str()) {
        return Err(bad(at, "has an unknown comparison"));
    }
    Ok(())
}

fn check_text(at: &str, cfg: &Value, key: &str, max: usize, required: bool) -> AppResult<()> {
    match cfg.get(key) {
        None | Some(Value::Null) if !required => Ok(()),
        Some(Value::String(s)) if !s.trim().is_empty() && s.chars().count() <= max => Ok(()),
        Some(Value::String(s)) if s.trim().is_empty() && !required => Ok(()),
        _ => Err(bad(&format!("{at}.{key}"), &format!("must be text of at most {max} characters"))),
    }
}

/// Who a step addresses: the record's owner/assignee, or a named user.
fn check_person(at: &str, v: Option<&Value>, allow_none: bool) -> AppResult<()> {
    match v.and_then(Value::as_str) {
        Some("owner") => Ok(()),
        Some(s) if Uuid::parse_str(s).is_ok() => Ok(()),
        None if allow_none => Ok(()),
        _ => Err(bad(at, "must be owner or a person")),
    }
}

/// Built-in fields a `set_fields` step may change, by record type.
pub fn settable(entity: &str) -> &'static [&'static str] {
    match entity {
        "lead" => &["status"],
        "customer" => &["status"],
        "opportunity" => &["probability"],
        "task" => &["priority", "status"],
        _ => &[],
    }
}

fn check_step(at: &str, entity: &str, s: &Step) -> AppResult<()> {
    if !STEP_TYPES.contains(&s.kind.as_str()) {
        return Err(bad(at, "has an unknown step type"));
    }
    let c = &s.config;
    if !c.is_object() && !c.is_null() {
        return Err(bad(at, "settings must be an object"));
    }
    match s.kind.as_str() {
        "create_task" => {
            check_text(at, c, "title", 200, true)?;
            check_text(at, c, "description", 4000, false)?;
            check_person(&format!("{at}.assignee"), c.get("assignee"), true)?;
            if let Some(d) = c.get("due_in_days").filter(|v| !v.is_null())
                && !d.as_i64().is_some_and(|d| (0..=365).contains(&d))
            {
                return Err(bad(&format!("{at}.due_in_days"), "must be 0–365"));
            }
            if let Some(p) = str_of(c, "priority")
                && !["low", "medium", "high", "urgent"].contains(&p)
            {
                return Err(bad(&format!("{at}.priority"), "must be low, medium, high or urgent"));
            }
        }
        "set_fields" => {
            let Some(values) = c.get("values").and_then(Value::as_object).filter(|m| !m.is_empty()) else {
                return Err(bad(&format!("{at}.values"), "choose at least one field to set"));
            };
            for k in values.keys() {
                if !(settable(entity).contains(&k.as_str()) || k.starts_with("custom.")) {
                    return Err(bad(&format!("{at}.values.{k}"), "cannot be set by a workflow"));
                }
            }
        }
        "assign_owner" => {
            let users: Vec<&str> = c
                .get("users")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            if users.is_empty() || users.len() > 50 || users.iter().any(|u| Uuid::parse_str(u).is_err()) {
                return Err(bad(&format!("{at}.users"), "choose 1–50 people"));
            }
            if let Some(m) = str_of(c, "mode")
                && m != "round_robin"
                && m != "first"
            {
                return Err(bad(&format!("{at}.mode"), "must be round_robin or first"));
            }
        }
        "add_note" => {
            check_text(at, c, "body", 4000, true)?;
        }
        "send_email" => {
            let to = str_of(c, "to").unwrap_or("");
            let ok = to == "owner"
                || to == "record"
                || (to.contains('@') && to.len() <= 254 && !to.contains(char::is_whitespace));
            if !ok {
                return Err(bad(&format!("{at}.to"), "must be owner, record or an email address"));
            }
            check_text(at, c, "subject", 200, true)?;
            check_text(at, c, "body", 10_000, true)?;
        }
        "wait" => {
            let amount = c.get("amount").and_then(Value::as_i64).unwrap_or(0);
            let unit = str_of(c, "unit").unwrap_or("");
            let max = match unit {
                "minutes" => 60 * 24 * 30,
                "hours" => 24 * 90,
                "days" => 365,
                _ => return Err(bad(&format!("{at}.unit"), "must be minutes, hours or days")),
            };
            if !(1..=max).contains(&amount) {
                return Err(bad(&format!("{at}.amount"), "is out of range"));
            }
        }
        "request_approval" => {
            let approvers: Vec<&Value> =
                c.get("approvers").and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default();
            let ok = !approvers.is_empty()
                && approvers.len() <= 20
                && approvers.iter().all(|v| {
                    v.as_str().is_some_and(|s| s == "owner" || s == "owner_manager" || Uuid::parse_str(s).is_ok())
                });
            if !ok {
                return Err(bad(&format!("{at}.approvers"), "choose 1–20 approvers"));
            }
            if !["any", "all", "sequence"].contains(&str_of(c, "mode").unwrap_or("")) {
                return Err(bad(&format!("{at}.mode"), "must be any, all or sequence"));
            }
            check_text(at, c, "title", 200, true)?;
            check_text(at, c, "details", 4000, false)?;
            if let Some(d) = c.get("expires_in_days").filter(|v| !v.is_null())
                && !d.as_i64().is_some_and(|d| (1..=90).contains(&d))
            {
                return Err(bad(&format!("{at}.expires_in_days"), "must be 1–90"));
            }
        }
        "check" => {
            let cond: Conditions = serde_json::from_value(c.get("conditions").cloned().unwrap_or(json!({})))
                .map_err(|_| bad(&format!("{at}.conditions"), "are not valid"))?;
            if cond.rules.is_empty() || cond.rules.len() > MAX_RULES {
                return Err(bad(&format!("{at}.conditions"), "add 1–20 conditions"));
            }
            for (i, r) in cond.rules.iter().enumerate() {
                check_rule(&format!("{at}.conditions.rules.{i}"), r)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The record as workflows see it: plain fields plus `custom` values.
pub async fn snapshot(ctx: &mut CompanyCtx, entity: &str, id: Uuid) -> AppResult<Option<Value>> {
    let sql = match entity {
        "lead" => {
            "SELECT jsonb_build_object('id', l.id, 'full_name', l.full_name, 'company_name', l.company_name,
                    'title', l.title, 'email', l.email, 'phone', l.phone, 'status', l.status, 'score', l.score,
                    'estimated_value', l.estimated_value, 'currency', l.currency, 'source', s.name, 'tags', to_jsonb(l.tags),
                    'owner_user_id', l.owner_user_id, 'owner_name', coalesce(u.display_name, u.full_name),
                    'owner_email', u.email, 'custom', l.custom_data)
               FROM leads l LEFT JOIN lead_sources s ON s.id = l.source_id LEFT JOIN users u ON u.id = l.owner_user_id
              WHERE l.id = $1 AND l.deleted_at IS NULL"
        }
        "customer" => {
            "SELECT jsonb_build_object('id', c.id, 'display_name', c.display_name, 'kind', c.kind, 'email', c.email,
                    'phone', c.phone, 'status', c.status, 'industry', c.industry, 'tags', to_jsonb(c.tags),
                    'owner_user_id', c.owner_user_id, 'owner_name', coalesce(u.display_name, u.full_name),
                    'owner_email', u.email, 'custom', c.custom_data)
               FROM customers c LEFT JOIN users u ON u.id = c.owner_user_id
              WHERE c.id = $1 AND c.deleted_at IS NULL"
        }
        "opportunity" => {
            "SELECT jsonb_build_object('id', o.id, 'title', o.title, 'amount', o.amount, 'currency', o.currency,
                    'probability', o.probability, 'status', o.status, 'stage', st.name, 'pipeline', p.name,
                    'customer_name', c.display_name, 'customer_email', c.email, 'expected_close_date', o.expected_close_date,
                    'owner_user_id', o.owner_user_id, 'owner_name', coalesce(u.display_name, u.full_name),
                    'owner_email', u.email, 'custom', o.custom_data)
               FROM opportunities o JOIN pipeline_stages st ON st.id = o.stage_id JOIN pipelines p ON p.id = o.pipeline_id
               LEFT JOIN customers c ON c.id = o.customer_id LEFT JOIN users u ON u.id = o.owner_user_id
              WHERE o.id = $1 AND o.deleted_at IS NULL"
        }
        "task" => {
            "SELECT jsonb_build_object('id', t.id, 'title', t.title, 'status', t.status, 'priority', t.priority,
                    'due_date', t.due_date, 'project', p.name, 'owner_user_id', t.assignee_user_id,
                    'owner_name', coalesce(u.display_name, u.full_name), 'owner_email', u.email, 'custom', t.custom_data)
               FROM tasks t LEFT JOIN projects p ON p.id = t.project_id LEFT JOIN users u ON u.id = t.assignee_user_id
              WHERE t.id = $1 AND t.deleted_at IS NULL"
        }
        _ => return Ok(None),
    };
    Ok(sqlx::query_scalar(sql).bind(id).fetch_optional(ctx.tx.conn()).await?)
}

/// Keys of a change map, with custom values expanded to `custom.<key>`.
pub fn changed_keys(changes: &Map<String, Value>) -> Vec<String> {
    let mut out = Vec::new();
    for (k, v) in changes {
        if k == "custom" {
            let (from, to) = (v.get("from").and_then(Value::as_object), v.get("to").and_then(Value::as_object));
            let mut keys: std::collections::BTreeSet<&String> = std::collections::BTreeSet::new();
            keys.extend(from.into_iter().flat_map(|m| m.keys()));
            keys.extend(to.into_iter().flat_map(|m| m.keys()));
            for ck in keys {
                if from.and_then(|m| m.get(ck)) != to.and_then(|m| m.get(ck)) {
                    out.push(format!("custom.{ck}"));
                }
            }
        } else {
            out.push(k.clone());
        }
    }
    out
}

/// Queue runs of the active workflows listening for this event, and
/// deliveries for webhooks subscribed to it. Call inside the transaction
/// that makes the change, after the change.
pub async fn emit(
    ctx: &mut CompanyCtx,
    entity: &str,
    event: &str,
    record_id: Uuid,
    changed: &[String],
) -> AppResult<()> {
    let wfs: Vec<(Uuid, Uuid, Value)> = sqlx::query_as(
        "SELECT w.id, v.id, v.definition FROM workflows w
           JOIN workflow_versions v ON v.workflow_id = w.id AND v.number = w.published_version
          WHERE w.is_active AND w.deleted_at IS NULL AND w.trigger_entity = $1 AND w.trigger_event = $2",
    )
    .bind(entity)
    .bind(event)
    .fetch_all(ctx.tx.conn())
    .await?;
    let hook_event = format!("{entity}.{event}");
    let hooked = crate::integrations::webhooks::listening(ctx, &hook_event).await?;
    if wfs.is_empty() && !hooked {
        return Ok(());
    }
    let Some(payload) = snapshot(ctx, entity, record_id).await? else { return Ok(()) };
    if hooked {
        crate::integrations::webhooks::enqueue(ctx, &hook_event, record_id, &payload).await?;
    }
    for (wid, vid, def) in wfs {
        let Ok(def) = serde_json::from_value::<Definition>(def) else { continue };
        if let Some(f) = &def.trigger.field
            && !changed.iter().any(|c| c == f)
        {
            continue;
        }
        if !conditions_hold(&def.conditions, &payload) {
            continue;
        }
        sqlx::query(
            "INSERT INTO workflow_runs (company_id, workflow_id, version_id, event, record_type, record_id, payload, started_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(ctx.company_id())
        .bind(wid)
        .bind(vid)
        .bind(event)
        .bind(entity)
        .bind(record_id)
        .bind(&payload)
        .bind(ctx.user.user_id)
        .execute(ctx.tx.conn())
        .await?;
    }
    Ok(())
}

/// Events for an update: `updated` always, plus the specific ones the
/// changed keys imply.
pub async fn emit_update(
    ctx: &mut CompanyCtx,
    entity: &str,
    record_id: Uuid,
    changes: &Map<String, Value>,
    extra: &[&str],
) -> AppResult<()> {
    let keys = changed_keys(changes);
    emit(ctx, entity, "updated", record_id, &keys).await?;
    for e in extra {
        emit(ctx, entity, e, record_id, &keys).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(steps: Value) -> Definition {
        serde_json::from_value(json!({ "trigger": { "entity": "lead", "event": "created" }, "steps": steps })).unwrap()
    }

    #[test]
    fn templates_and_conditions() {
        let p = json!({ "full_name": "Asha", "score": 72, "tags": ["vip", "ayur"], "custom": { "region": "west" } });
        assert_eq!(
            render("Call {{ full_name }} ({{custom.region}}) {{missing}}— {{tags}}", &p),
            "Call Asha (west) — vip, ayur"
        );
        assert_eq!(render("open {{ never closed", &p), "open {{ never closed");
        let c: Conditions = serde_json::from_value(json!({ "rules": [
            { "field": "score", "op": "gte", "value": 50 }, { "field": "custom.region", "op": "eq", "value": "west" }] }))
        .unwrap();
        assert!(conditions_hold(&c, &p));
        let any: Conditions = serde_json::from_value(json!({ "mode": "any", "rules": [
            { "field": "score", "op": "lt", "value": 10 }, { "field": "custom.region", "op": "eq", "value": "west" }] }))
        .unwrap();
        assert!(conditions_hold(&any, &p));
        let none: Conditions =
            serde_json::from_value(json!({ "rules": [{ "field": "custom.x", "op": "not_empty" }] })).unwrap();
        assert!(!conditions_hold(&none, &p));
    }

    #[test]
    fn validation() {
        assert!(validate(&def(json!([])), false).is_ok());
        let unfinished = def(json!([{ "id": "a", "type": "add_note", "config": {} }]));
        assert!(validate(&unfinished, false).is_ok(), "drafts may be unfinished");
        assert!(validate(&unfinished, true).is_err());
        assert!(validate(&def(json!([{ "id": "a", "type": "explode", "config": {} }])), false).is_err());
        assert!(validate(&def(json!([])), true).is_err(), "publishing needs a step");
        let ok = json!([
            { "id": "a", "type": "create_task", "config": { "title": "Call {{full_name}}", "assignee": "owner", "due_in_days": 1 } },
            { "id": "b", "type": "wait", "config": { "amount": 2, "unit": "days" } },
            { "id": "c", "type": "check", "config": { "conditions": { "rules": [{ "field": "status", "op": "eq", "value": "new" }] } } },
            { "id": "d", "type": "send_email", "config": { "to": "owner", "subject": "New lead", "body": "{{full_name}}" } },
            { "id": "e", "type": "set_fields", "config": { "values": { "status": "contacted", "custom.region": "west" } } },
            { "id": "f", "type": "assign_owner", "config": { "users": [Uuid::nil()], "mode": "round_robin" } },
            { "id": "g", "type": "add_note", "config": { "body": "Auto-followed" } }
        ]);
        assert!(validate(&def(ok), true).is_ok());
        for bad in [
            json!([{ "id": "a", "type": "explode", "config": {} }]),
            json!([{ "id": "a", "type": "wait", "config": { "amount": 0, "unit": "days" } }]),
            json!([{ "id": "a", "type": "send_email", "config": { "to": "nobody", "subject": "x", "body": "y" } }]),
            json!([{ "id": "a", "type": "set_fields", "config": { "values": { "score": 99 } } }]),
            json!([{ "id": "a", "type": "add_note", "config": {} }, { "id": "a", "type": "add_note", "config": { "body": "x" } }]),
        ] {
            assert!(validate(&def(bad.clone()), true).is_err(), "{bad}");
        }
        let wrong_event: Definition =
            serde_json::from_value(json!({ "trigger": { "entity": "task", "event": "won" } })).unwrap();
        assert!(validate(&wrong_event, false).is_err());
    }

    #[test]
    fn changed_custom_keys() {
        let mut m = Map::new();
        m.insert("status".into(), json!({ "from": "new", "to": "qualified" }));
        m.insert("custom".into(), json!({ "from": { "a": 1, "b": 2 }, "to": { "a": 1, "b": 3, "c": 4 } }));
        assert_eq!(changed_keys(&m), vec!["custom.b".to_string(), "custom.c".to_string(), "status".to_string()]);
    }
}
