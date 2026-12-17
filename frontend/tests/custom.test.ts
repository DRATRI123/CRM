import { describe, expect, it } from "vitest";

import type { CustomField, FieldType } from "@/lib/api";
import { checkFormula, compare, derive, evalFormula, formatRow, parseFormula, references, roundTo, sanitizeView, sectionsOf, slugKey } from "@/lib/custom";

function field(key: string, field_type: FieldType, options: CustomField["options"] = {}): CustomField {
  return { id: key, module_id: "m", key, label: key, field_type, required: false, is_unique: false, help_text: null, options, position: 0, archived_at: null, version: 1 };
}

const nums = (vals: Record<string, number>) => (k: string) => (vals[k] !== undefined ? { num: vals[k] } : null);

describe("formulas", () => {
  it("follows precedence and functions like the server", () => {
    expect(evalFormula(parseFormula("1 + 2 * 3"), nums({}))).toBe(7);
    expect(evalFormula(parseFormula("(1 + 2) * 3"), nums({}))).toBe(9);
    expect(evalFormula(parseFormula("-qty * 2"), nums({ qty: 4 }))).toBe(-8);
    expect(evalFormula(parseFormula("round(qty / 3, 2)"), nums({ qty: 10 }))).toBe(3.33);
    expect(evalFormula(parseFormula("max(a, b, 3) - min(a, b)"), nums({ a: 1, b: 9 }))).toBe(8);
    expect(evalFormula(parseFormula("abs(a)"), nums({ a: -2.5 }))).toBe(2.5);
  });
  it("is empty for missing values and division by zero", () => {
    expect(evalFormula(parseFormula("a + 1"), nums({}))).toBeNull();
    expect(evalFormula(parseFormula("a / b"), nums({ a: 1, b: 0 }))).toBeNull();
  });
  it("counts days between dates", () => {
    const get = (k: string) => (k === "from" ? { date: "2026-11-01" } : k === "to" ? { date: "2027-11-01" } : null);
    expect(evalFormula(parseFormula("days(from, to)"), get)).toBe(365);
  });
  it("rejects what the server rejects", () => {
    for (const bad of ["", "1 +", "qty * (", "foo(1)", "days(1, 2)", "round()", "1 2", "a $ b", "Qty"]) expect(() => parseFormula(bad), bad).toThrow();
  });
  it("lists references", () => {
    expect(references(parseFormula("qty * rate + days(a, b) + qty"))).toEqual({ nums: ["qty", "rate"], dates: ["a", "b"] });
  });
  it("rounds half away from zero", () => {
    expect(roundTo(2.5, 0)).toBe(3);
    expect(roundTo(-2.5, 0)).toBe(-3);
    expect(roundTo(1.005 * 1000, 0)).toBe(1005);
  });
  it("checks formulas against the module", () => {
    const fields = [field("qty", "number"), field("name", "text"), field("on", "date")];
    expect(checkFormula("qty * 2", fields, "x")).toBeNull();
    expect(checkFormula("name * 2", fields, "x")).toMatch(/not a number/);
    expect(checkFormula("nope", fields, "x")).toMatch(/not a field/);
    expect(checkFormula("days(on, qty)", fields, "x")).toMatch(/date/);
  });
});

describe("derived values", () => {
  it("computes chained formulas and hides conditional fields", () => {
    const fields = [
      field("qty", "number"),
      field("price", "currency"),
      field("total", "formula", { formula: "qty * price", decimals: 2 }),
      field("with_tax", "formula", { formula: "total * 1.18", decimals: 2 }),
      field("kind", "select", { choices: [{ value: "b2b", label: "B2B" }] }),
      field("gstin", "text", { visible_if: { field: "kind", op: "eq", value: "b2b" } }),
    ];
    const d = derive(fields, { qty: 3, price: 100.5, gstin: "24AAA" });
    expect(d.total).toBe(301.5);
    expect(d.with_tax).toBe(355.77);
    expect(d.gstin).toBeUndefined();
    expect(derive(fields, { kind: "b2b", gstin: "24AAA" }).gstin).toBe("24AAA");
  });
});

describe("conditions", () => {
  it("compares like the server", () => {
    expect(compare("Gold", "eq", "gold")).toBe(true);
    expect(compare(5, "gt", "4")).toBe(true);
    expect(compare("2026-12-01", "lt", "2026-12-17")).toBe(true);
    expect(compare(["a", "b"], "contains", "b")).toBe(true);
    expect(compare(undefined, "empty", null)).toBe(true);
    expect(compare(undefined, "neq", "x")).toBe(true);
    expect(compare(undefined, "eq", "x")).toBe(false);
    expect(compare("b", "in", ["a", "b"])).toBe(true);
    expect(compare("Ayurveda clinic", "contains", "CLINIC")).toBe(true);
    expect(compare(true, "eq", true)).toBe(true);
  });
  it("formats rows and cells", () => {
    const r = { number: 1, title: "A", owner_user_id: null, created_at: "", updated_at: "", data: { value: 5000, grade: "organic" } };
    const f = formatRow(
      [
        { field: "value", op: "gt", value: 3000, tone: "green", whole_row: false },
        { field: "grade", op: "eq", value: "organic", tone: "blue", whole_row: true },
        { field: "value", op: "gt", value: 1, tone: "red", whole_row: false },
      ],
      r,
    );
    expect(f).toEqual({ row: "blue", cells: { value: "green" } });
  });
  it("drops stale parts of saved views", () => {
    const v = sanitizeView({ columns: ["number", "gone", "qty"], filters: [{ field: "gone", op: "eq", value: 1 }], sort: { field: "gone", dir: "asc" }, formatting: [] }, [field("qty", "number")]);
    expect(v).toEqual({ columns: ["number", "qty"], filters: [], sort: null, formatting: [] });
  });
  it("derives keys like the server", () => {
    expect(slugKey("Purchase Orders!")).toBe("purchase_orders");
    expect(slugKey("2026 plan")).toBe("f_2026_plan");
  });
});

describe("form sections", () => {
  it("keeps active fields in layout order and collects unplaced ones", () => {
    const archived = { ...field("old", "text"), archived_at: "2026-12-01T00:00:00Z" };
    const fields = [field("region", "select"), field("gstin", "text"), field("limit", "currency"), archived];
    const out = sectionsOf(fields, [
      { title: "Billing", columns: 1, fields: ["gstin", "old", "missing"] },
      { title: "Empty", columns: 2, fields: ["old"] },
    ]);
    expect(out).toEqual([
      { title: "Billing", columns: 1, fields: ["gstin"] },
      { title: null, columns: 2, fields: ["region", "limit"] },
    ]);
  });
});
