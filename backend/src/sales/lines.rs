//! Priced lines shared by quotations and sales orders. All arithmetic runs
//! in PostgreSQL `numeric`:
//!
//! - gross = round(quantity × unit price, 2)
//! - net   = round(gross × (100 − discount %) / 100, 2)
//! - tax   = round(net × tax % / 100, 2)
//!
//! and the document totals are the sums (total = net + tax).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{clean_decimal, clean_percent, is_zero};
use crate::{
    auth::invalid,
    company::{CompanyCtx, clean_optional, clean_required},
    crm::clean_money,
    error::AppResult,
};

pub const MAX_LINES: usize = 200;

#[derive(Debug, Clone, Copy)]
pub enum Doc {
    Quotation,
    Order,
}

impl Doc {
    fn tables(self) -> (&'static str, &'static str) {
        match self {
            Doc::Quotation => ("quotations", "quotation_lines"),
            Doc::Order => ("sales_orders", "sales_order_lines"),
        }
    }
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct LineInput {
    pub description: String,
    /// Decimal string, up to 3 decimals, greater than zero.
    pub quantity: String,
    /// E.g. `pcs`, `kg`, `hours`.
    #[serde(default)]
    pub unit: Option<String>,
    /// Decimal string, up to 2 decimals.
    pub unit_price: String,
    /// 0–100, up to 2 decimals.
    #[serde(default)]
    pub discount_pct: Option<String>,
    /// 0–100, up to 2 decimals (e.g. GST rate).
    #[serde(default)]
    pub tax_pct: Option<String>,
}

#[derive(Debug, Serialize, ToSchema, sqlx::FromRow)]
pub struct Line {
    pub id: Uuid,
    pub position: i16,
    pub description: String,
    pub quantity: String,
    pub unit: Option<String>,
    pub unit_price: String,
    pub discount_pct: String,
    pub tax_pct: String,
    pub gross: String,
    pub net: String,
    pub tax: String,
    /// net + tax.
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanLine {
    pub description: String,
    pub quantity: String,
    pub unit: Option<String>,
    pub unit_price: String,
    pub discount_pct: String,
    pub tax_pct: String,
}

pub fn clean(lines: &[LineInput]) -> AppResult<Vec<CleanLine>> {
    if lines.len() > MAX_LINES {
        return Err(invalid("lines", "a document can have at most 200 lines"));
    }
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let f = |name: &str| format!("lines[{i}].{name}");
            let quantity = clean_decimal(&f("quantity"), &l.quantity, 9, 3)?
                .ok_or_else(|| invalid(&f("quantity"), "is required"))?;
            if is_zero(&quantity) {
                return Err(invalid(&f("quantity"), "must be greater than zero"));
            }
            Ok(CleanLine {
                description: clean_required(&f("description"), &l.description, 500)?,
                quantity,
                unit: clean_optional(&f("unit"), l.unit.as_deref().unwrap_or(""), 16)?,
                unit_price: clean_money(&f("unit_price"), &l.unit_price)?
                    .ok_or_else(|| invalid(&f("unit_price"), "is required"))?,
                discount_pct: clean_percent(&f("discount_pct"), l.discount_pct.as_deref())?,
                tax_pct: clean_percent(&f("tax_pct"), l.tax_pct.as_deref())?,
            })
        })
        .collect()
}

/// Replace a document's lines and recompute its totals.
pub async fn replace(ctx: &mut CompanyCtx, doc: Doc, id: Uuid, lines: &[CleanLine]) -> AppResult<()> {
    let (_, table) = doc.tables();
    sqlx::query(&format!("DELETE FROM {table} WHERE document_id = $1")).bind(id).execute(ctx.tx.conn()).await?;
    let col = |f: fn(&CleanLine) -> String| lines.iter().map(f).collect::<Vec<String>>();
    let units: Vec<Option<String>> = lines.iter().map(|l| l.unit.clone()).collect();
    sqlx::query(&format!(
        "INSERT INTO {table} (company_id, document_id, position, description, quantity, unit, unit_price,
                              discount_pct, tax_pct, gross, net, tax)
         SELECT $1, $2, (r.ord - 1)::smallint, r.description, v.q, r.unit, v.p, v.d, v.t, g.gross, n.net,
                round(n.net * v.t / 100, 2)
           FROM unnest($3::text[], $4::text[], $5::text[], $6::text[], $7::text[], $8::text[])
                WITH ORDINALITY AS r(description, q, unit, p, d, t, ord)
          CROSS JOIN LATERAL (SELECT r.q::numeric AS q, r.p::numeric AS p, r.d::numeric AS d, r.t::numeric AS t) v
          CROSS JOIN LATERAL (SELECT round(v.q * v.p, 2) AS gross) g
          CROSS JOIN LATERAL (SELECT round(g.gross * (100 - v.d) / 100, 2) AS net) n"
    ))
    .bind(ctx.company_id())
    .bind(id)
    .bind(col(|l| l.description.clone()))
    .bind(col(|l| l.quantity.clone()))
    .bind(units)
    .bind(col(|l| l.unit_price.clone()))
    .bind(col(|l| l.discount_pct.clone()))
    .bind(col(|l| l.tax_pct.clone()))
    .execute(ctx.tx.conn())
    .await?;
    recompute(ctx, doc, id).await
}

/// Recompute a document's totals from its lines.
pub async fn recompute(ctx: &mut CompanyCtx, doc: Doc, id: Uuid) -> AppResult<()> {
    let (parent, table) = doc.tables();
    sqlx::query(&format!(
        "UPDATE {parent} d SET subtotal = t.subtotal, discount_total = t.discount_total, tax_total = t.tax_total,
                total = t.total
           FROM (SELECT coalesce(sum(gross), 0) AS subtotal, coalesce(sum(gross - net), 0) AS discount_total,
                        coalesce(sum(tax), 0) AS tax_total, coalesce(sum(net + tax), 0) AS total
                   FROM {table} WHERE document_id = $1) t
          WHERE d.id = $1
            AND (d.subtotal, d.discount_total, d.tax_total, d.total)
                IS DISTINCT FROM (t.subtotal, t.discount_total, t.tax_total, t.total)"
    ))
    .bind(id)
    .execute(ctx.tx.conn())
    .await?;
    Ok(())
}

pub async fn load(ctx: &mut CompanyCtx, doc: Doc, id: Uuid) -> AppResult<Vec<Line>> {
    let (_, table) = doc.tables();
    Ok(sqlx::query_as(&format!(
        "SELECT id, position, description, quantity::text AS quantity, unit, unit_price::text AS unit_price,
                discount_pct::text AS discount_pct, tax_pct::text AS tax_pct, gross::text AS gross, net::text AS net,
                tax::text AS tax, (net + tax)::text AS amount
           FROM {table} WHERE document_id = $1 ORDER BY position"
    ))
    .bind(id)
    .fetch_all(ctx.tx.conn())
    .await?)
}

/// Copy a quotation's lines onto a sales order.
pub async fn copy_quote_to_order(ctx: &mut CompanyCtx, quote: Uuid, order: Uuid) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO sales_order_lines (company_id, document_id, position, description, quantity, unit, unit_price,
                                        discount_pct, tax_pct, gross, net, tax)
         SELECT company_id, $2, position, description, quantity, unit, unit_price, discount_pct, tax_pct, gross, net, tax
           FROM quotation_lines WHERE document_id = $1",
    )
    .bind(quote)
    .bind(order)
    .execute(ctx.tx.conn())
    .await?;
    recompute(ctx, Doc::Order, order).await
}

/// Number of lines a document has.
pub async fn count(ctx: &mut CompanyCtx, doc: Doc, id: Uuid) -> AppResult<i64> {
    let (_, table) = doc.tables();
    Ok(sqlx::query_scalar(&format!("SELECT count(*) FROM {table} WHERE document_id = $1"))
        .bind(id)
        .fetch_one(ctx.tx.conn())
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(q: &str, p: &str) -> LineInput {
        LineInput {
            description: "Ashwagandha churna 100 g".into(),
            quantity: q.into(),
            unit: Some("jar".into()),
            unit_price: p.into(),
            discount_pct: Some("5".into()),
            tax_pct: Some("12".into()),
        }
    }

    #[test]
    fn lines_are_validated_and_normalised() {
        let c = clean(&[line("2", "349.5")]).unwrap();
        assert_eq!(c[0].quantity, "2.000");
        assert_eq!(c[0].unit_price, "349.50");
        assert_eq!(c[0].discount_pct, "5.00");
        assert_eq!(c[0].tax_pct, "12.00");
        assert!(clean(&[line("0", "10")]).is_err());
        assert!(clean(&[line("1", "")]).is_err());
        assert!(clean(&[line("1.0001", "10")]).is_err());
        let mut bad = line("1", "10");
        bad.tax_pct = Some("101".into());
        assert!(clean(&[bad]).is_err());
        let many: Vec<LineInput> = (0..201).map(|_| line("1", "1")).collect();
        assert!(clean(&many).is_err());
    }
}
