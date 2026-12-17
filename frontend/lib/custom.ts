/**
 * No-code modules: the same rules the API applies (backend/src/custom), used
 * for live previews — formula results, conditional fields, filters and
 * conditional formatting — before anything is saved. The server stays the
 * authority; these only keep the form honest while typing.
 */
import type { Condition, ConditionOp, CustomField, FieldType, FormatRule, FormatTone, LayoutSection, RecordData, ViewConfig } from "./api";

export const FIELD_TYPES: FieldType[] = [
  "text",
  "textarea",
  "number",
  "currency",
  "percent",
  "date",
  "datetime",
  "boolean",
  "select",
  "multi_select",
  "email",
  "phone",
  "url",
  "user",
  "relation",
  "formula",
];
export const NO_UNIQUE: FieldType[] = ["boolean", "multi_select", "formula", "textarea"];
export const BUILTIN_COLUMNS = ["number", "title", "owner", "created_at", "updated_at"] as const;
export const OPS: ConditionOp[] = ["eq", "neq", "contains", "not_contains", "gt", "gte", "lt", "lte", "empty", "not_empty", "in"];
export const TONES: FormatTone[] = ["green", "amber", "red", "blue", "gray"];
export const MODULE_ICONS = [
  "box", "briefcase", "building", "calendar", "car", "clipboard", "file-text", "flask", "gift", "globe", "graduation-cap",
  "hammer", "heart-pulse", "home", "leaf", "map-pin", "package", "pill", "shopping-bag", "stethoscope", "tag", "truck",
  "users", "wrench",
] as const;
export const MODULE_COLORS = ["#0f766e", "#15803d", "#b45309", "#c2410c", "#be123c", "#7c3aed", "#1d4ed8", "#0e7490", "#4d7c0f", "#475569"];

export function isNumeric(t: FieldType): boolean {
  return t === "number" || t === "currency" || t === "percent" || t === "formula";
}

/** Operators that make sense for a field type (or a built-in column). */
export function opsFor(t: FieldType | "builtin_text" | "builtin_number" | "builtin_date"): ConditionOp[] {
  if (t === "boolean") return ["eq", "neq", "empty", "not_empty"];
  if (t === "multi_select") return ["contains", "not_contains", "in", "empty", "not_empty"];
  if (t === "select" || t === "user" || t === "relation") return ["eq", "neq", "in", "empty", "not_empty"];
  if (isNumeric(t as FieldType) || t === "builtin_number" || t === "date" || t === "datetime" || t === "builtin_date")
    return ["eq", "neq", "gt", "gte", "lt", "lte", "empty", "not_empty"];
  return ["eq", "neq", "contains", "not_contains", "empty", "not_empty"];
}

export function needsValue(op: ConditionOp): boolean {
  return op !== "empty" && op !== "not_empty";
}

// ---------------------------------------------------------------------------
// Formulas (mirrors backend/src/custom/formula.rs)
// ---------------------------------------------------------------------------
export type Expr =
  | { k: "num"; v: number }
  | { k: "field"; name: string }
  | { k: "neg"; x: Expr }
  | { k: "bin"; op: "+" | "-" | "*" | "/"; a: Expr; b: Expr }
  | { k: "call"; name: string; args: Expr[] };
type Tok = { t: "num"; v: number } | { t: "id"; v: string } | { t: "op"; v: string };

const MAX_LEN = 500;
const MAX_DEPTH = 32;

function lex(src: string): Tok[] {
  if (src.length > MAX_LEN) throw new Error(`must be at most ${MAX_LEN} characters`);
  const out: Tok[] = [];
  let i = 0;
  const digit = (c: string | undefined) => c !== undefined && c >= "0" && c <= "9";
  const lower = (c: string | undefined) => c !== undefined && c >= "a" && c <= "z";
  while (i < src.length) {
    const c = src[i]!;
    if (/\s/.test(c)) i++;
    else if (digit(c) || (c === "." && digit(src[i + 1]))) {
      const start = i;
      while (i < src.length && (digit(src[i]) || src[i] === ".")) i++;
      const s = src.slice(start, i);
      if (!/^\d*\.?\d+$|^\d+\.$/.test(s)) throw new Error(`\`${s}\` is not a number`);
      out.push({ t: "num", v: Number(s) });
    } else if (lower(c) || c === "_") {
      const start = i;
      while (i < src.length && (lower(src[i]) || digit(src[i]) || src[i] === "_")) i++;
      out.push({ t: "id", v: src.slice(start, i) });
    } else if ("+-*/(),".includes(c)) {
      out.push({ t: "op", v: c });
      i++;
    } else throw new Error(`unexpected \`${c}\``);
  }
  return out;
}

function checkCall(name: string, args: Expr[]) {
  let ok: boolean;
  switch (name) {
    case "round":
      ok = args.length >= 1 && args.length <= 2;
      break;
    case "abs":
      ok = args.length === 1;
      break;
    case "min":
    case "max":
      ok = args.length >= 1 && args.length <= 20;
      break;
    case "days":
      ok = args.length === 2 && args.every((a) => a.k === "field");
      break;
    default:
      throw new Error(`unknown function \`${name}\``);
  }
  if (!ok) throw new Error(name === "days" ? "days(from, to) takes two date fields" : `wrong number of arguments for ${name}(…)`);
}

/** Parse a formula; throws an Error whose message reads after "Formula …". */
export function parseFormula(src: string): Expr {
  const toks = lex(src);
  if (toks.length === 0) throw new Error("is empty");
  let pos = 0;
  let depth = 0;
  const peek = () => toks[pos];
  const eat = (op: string) => {
    const t = toks[pos];
    if (t && t.t === "op" && t.v === op) {
      pos++;
      return true;
    }
    return false;
  };
  const expr = (): Expr => {
    if (++depth > MAX_DEPTH) throw new Error("is nested too deeply");
    let left = term();
    for (let t = peek(); t && t.t === "op" && (t.v === "+" || t.v === "-"); t = peek()) {
      pos++;
      left = { k: "bin", op: t.v as "+" | "-", a: left, b: term() };
    }
    depth--;
    return left;
  };
  const term = (): Expr => {
    let left = unary();
    for (let t = peek(); t && t.t === "op" && (t.v === "*" || t.v === "/"); t = peek()) {
      pos++;
      left = { k: "bin", op: t.v as "*" | "/", a: left, b: unary() };
    }
    return left;
  };
  const unary = (): Expr => {
    if (eat("-")) {
      if (++depth > MAX_DEPTH) throw new Error("is nested too deeply");
      const x = unary();
      depth--;
      return { k: "neg", x };
    }
    return primary();
  };
  const primary = (): Expr => {
    const t = peek();
    if (!t) throw new Error("ends too early");
    if (t.t === "num") {
      pos++;
      return { k: "num", v: t.v };
    }
    if (t.t === "id") {
      pos++;
      if (!eat("(")) return { k: "field", name: t.v };
      const args: Expr[] = [];
      if (!eat(")")) {
        for (;;) {
          args.push(expr());
          if (eat(")")) break;
          if (!eat(",")) throw new Error(`expected \`,\` or \`)\` in ${t.v}(…)`);
        }
      }
      checkCall(t.v, args);
      return { k: "call", name: t.v, args };
    }
    if (t.v === "(") {
      pos++;
      const e = expr();
      if (!eat(")")) throw new Error("is missing a `)`");
      return e;
    }
    throw new Error(`unexpected \`${t.v}\``);
  };
  const e = expr();
  if (pos !== toks.length) throw new Error("has something extra at the end");
  return e;
}

/** Field keys a formula reads: `nums` as numbers, `dates` inside days(). */
export function references(e: Expr): { nums: string[]; dates: string[] } {
  const nums: string[] = [];
  const dates: string[] = [];
  const walk = (x: Expr) => {
    if (x.k === "field") nums.push(x.name);
    else if (x.k === "neg") walk(x.x);
    else if (x.k === "bin") {
      walk(x.a);
      walk(x.b);
    } else if (x.k === "call") {
      if (x.name === "days") x.args.forEach((a) => a.k === "field" && dates.push(a.name));
      else x.args.forEach(walk);
    }
  };
  walk(e);
  return { nums: [...new Set(nums)], dates: [...new Set(dates)] };
}

/** Half away from zero, like the server. */
export function roundTo(x: number, places: number): number {
  const f = 10 ** places;
  const r = Math.round(Math.abs(x) * f) / f;
  return x < 0 ? -r : r;
}

export type Input = { num: number } | { date: string };

function dayNumber(iso: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(iso);
  if (!m) return null;
  const t = Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  const d = new Date(t);
  return d.getUTCDate() === Number(m[3]) ? t / 86_400_000 : null;
}

/** Evaluate; `null` when a value is missing or a division by zero. */
export function evalFormula(e: Expr, get: (key: string) => Input | null): number | null {
  switch (e.k) {
    case "num":
      return e.v;
    case "field": {
      const v = get(e.name);
      return v && "num" in v ? v.num : null;
    }
    case "neg": {
      const x = evalFormula(e.x, get);
      return x === null ? null : -x;
    }
    case "bin": {
      const a = evalFormula(e.a, get);
      const b = evalFormula(e.b, get);
      if (a === null || b === null) return null;
      if (e.op === "+") return a + b;
      if (e.op === "-") return a - b;
      if (e.op === "*") return a * b;
      return b === 0 ? null : a / b;
    }
    case "call": {
      if (e.name === "days") {
        const date = (x: Expr) => {
          if (x.k !== "field") return null;
          const v = get(x.name);
          return v && "date" in v ? dayNumber(v.date) : null;
        };
        const from = date(e.args[0]!);
        const to = date(e.args[1]!);
        return from === null || to === null ? null : to - from;
      }
      const vals = e.args.map((a) => evalFormula(a, get));
      if (vals.some((v) => v === null)) return null;
      const n = vals as number[];
      const [x0 = 0, x1 = 0] = n;
      if (e.name === "round") return roundTo(x0, e.args.length > 1 ? Math.trunc(Math.min(6, Math.max(0, x1))) : 0);
      if (e.name === "abs") return Math.abs(x0);
      if (e.name === "min") return Math.min(...n);
      if (e.name === "max") return Math.max(...n);
      return null;
    }
  }
}

// ---------------------------------------------------------------------------
// Values and conditions (mirrors backend/src/custom/mod.rs)
// ---------------------------------------------------------------------------
export function isEmpty(v: unknown): boolean {
  if (v === undefined || v === null) return true;
  if (typeof v === "string") return v.trim() === "";
  if (Array.isArray(v)) return v.length === 0;
  return false;
}

function asNumber(v: unknown): number | null {
  if (typeof v === "number") return Number.isFinite(v) ? v : null;
  if (typeof v === "string" && v.trim() !== "") {
    const n = Number(v.trim().replace(/,/g, ""));
    return Number.isFinite(n) ? n : null;
  }
  return null;
}

function lowerText(v: unknown): string | null {
  if (typeof v === "string") return v.toLowerCase();
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  return null;
}

function eq(a: unknown, b: unknown): boolean {
  const x = asNumber(a);
  const y = asNumber(b);
  if (x !== null && y !== null && (typeof a === "number" || typeof b === "number")) return Math.abs(x - y) < 1e-9;
  const la = lowerText(a);
  return la !== null && la === lowerText(b);
}

export function compare(v: unknown, op: ConditionOp, target: unknown): boolean {
  const empty = isEmpty(v);
  if (op === "empty") return empty;
  if (op === "not_empty") return !empty;
  if (empty) return op === "neq" || op === "not_contains";
  switch (op) {
    case "eq":
      return Array.isArray(v) ? v.some((i) => eq(i, target)) : eq(v, target);
    case "neq":
      return Array.isArray(v) ? !v.some((i) => eq(i, target)) : !eq(v, target);
    case "contains":
    case "not_contains": {
      let hit: boolean;
      if (Array.isArray(v)) hit = v.some((i) => eq(i, target));
      else {
        const a = lowerText(v);
        const b = lowerText(target);
        hit = a !== null && b !== null && a.includes(b);
      }
      return (op === "contains") === hit;
    }
    case "in":
      return Array.isArray(target) && target.some((t) => eq(v, t));
    default: {
      let ord: number | null = null;
      const a = asNumber(v);
      const b = asNumber(target);
      if (a !== null && b !== null && typeof v === "number") ord = a === b ? 0 : a < b ? -1 : 1;
      else if (typeof v === "string" && typeof target === "string") ord = v === target ? 0 : v < target ? -1 : 1;
      if (ord === null) return false;
      if (op === "gt") return ord > 0;
      if (op === "gte") return ord >= 0;
      if (op === "lt") return ord < 0;
      return ord <= 0;
    }
  }
}

export function conditionHolds(c: Condition, data: RecordData): boolean {
  return compare(data[c.field], c.op, c.value ?? null);
}

export function isVisible(f: CustomField, data: RecordData): boolean {
  return !f.options.visible_if || conditionHolds(f.options.visible_if, data);
}

/** Formula results (rounded) and hidden values removed, as the server stores them. */
export function derive(fields: CustomField[], input: RecordData): RecordData {
  const data: RecordData = { ...input };
  const formulas: { f: CustomField; e: Expr; places: number }[] = [];
  for (const f of fields) {
    if (f.field_type !== "formula") continue;
    delete data[f.key];
    try {
      if (f.options.formula) formulas.push({ f, e: parseFormula(f.options.formula), places: f.options.decimals ?? 2 });
    } catch {
      /* an invalid stored formula has no value */
    }
  }
  for (let pass = 0; pass <= formulas.length; pass++) {
    let changed = false;
    for (const { f, e, places } of formulas) {
      const got = evalFormula(e, (k) => {
        const field = fields.find((x) => x.key === k);
        const v = data[k];
        if (!field || v === undefined || v === null) return null;
        if (field.field_type === "date" || field.field_type === "datetime") return typeof v === "string" ? { date: v.slice(0, 10) } : null;
        const n = asNumber(v);
        return n === null ? null : { num: n };
      });
      const next = got === null || !Number.isFinite(got) ? null : roundTo(got, places);
      const val = next === null || Math.abs(next) >= 1e13 ? undefined : next;
      if (data[f.key] !== val) {
        if (val === undefined) delete data[f.key];
        else data[f.key] = val;
        changed = true;
      }
    }
    if (!changed) break;
  }
  for (const f of fields) if (f.options.visible_if && !conditionHolds(f.options.visible_if, data)) delete data[f.key];
  return data;
}

/**
 * Check a formula against the module's fields the way the server will,
 * returning a message to show after "Formula" or null when it is fine.
 */
export function checkFormula(src: string, fields: CustomField[], ownKey: string): string | null {
  let e: Expr;
  try {
    e = parseFormula(src.trim());
  } catch (err) {
    return (err as Error).message;
  }
  const { nums, dates } = references(e);
  for (const r of nums) {
    const f = fields.find((x) => x.key === r && x.key !== ownKey && !x.archived_at);
    if (!f) return `\`${r}\` is not a field of this module`;
    if (!isNumeric(f.field_type)) return `\`${r}\` is not a number field (use days() for dates)`;
  }
  for (const r of dates) {
    const f = fields.find((x) => x.key === r && x.key !== ownKey && !x.archived_at);
    if (!f || (f.field_type !== "date" && f.field_type !== "datetime")) return `days() needs date fields; \`${r}\` is not one`;
  }
  return null;
}

// ---------------------------------------------------------------------------
// Views and formatting
// ---------------------------------------------------------------------------
export const EMPTY_VIEW: ViewConfig = { columns: [], filters: [], sort: null, formatting: [] };

/** Drop parts of a saved view that point at fields no longer in the module. */
export function sanitizeView(c: Partial<ViewConfig> | undefined, fields: CustomField[]): ViewConfig {
  const known = (k: string) => (BUILTIN_COLUMNS as readonly string[]).includes(k) || fields.some((f) => f.key === k && !f.archived_at);
  return {
    columns: (c?.columns ?? []).filter(known),
    filters: (c?.filters ?? []).filter((x) => known(x.field)),
    sort: c?.sort && known(c.sort.field) ? c.sort : null,
    formatting: (c?.formatting ?? []).filter((x) => known(x.field)),
  };
}

/** Columns a list shows when a view names none: number, title, then the first fields. */
export function defaultColumns(fields: CustomField[], titleKey: string | null): string[] {
  const rest = fields.filter((f) => !f.archived_at && f.key !== titleKey && f.field_type !== "textarea").slice(0, 4).map((f) => f.key);
  return ["number", "title", ...rest];
}

/** Value of a column for rules: built-ins come from the record itself. */
export function columnValue(
  col: string,
  r: { number: number; title: string; owner_user_id: string | null; created_at: string; updated_at: string; data: RecordData },
): unknown {
  switch (col) {
    case "number":
      return r.number;
    case "title":
      return r.title;
    case "owner":
      return r.owner_user_id;
    case "created_at":
      return r.created_at;
    case "updated_at":
      return r.updated_at;
    default:
      return r.data[col];
  }
}

/** Tones for a row: the first whole-row rule that holds, and per-cell tones. */
export function formatRow(
  rules: FormatRule[],
  r: Parameters<typeof columnValue>[1],
): { row: FormatTone | null; cells: Record<string, FormatTone> } {
  let row: FormatTone | null = null;
  const cells: Record<string, FormatTone> = {};
  for (const rule of rules) {
    if (!compare(columnValue(rule.field, r), rule.op, rule.value ?? null)) continue;
    if (rule.whole_row) row ??= rule.tone;
    else cells[rule.field] ??= rule.tone;
  }
  return { row, cells };
}

export const toneClass: Record<FormatTone, string> = {
  green: "bg-success-soft text-success",
  amber: "bg-warning-soft text-warning",
  red: "bg-danger-soft text-danger",
  blue: "bg-info-soft text-info",
  gray: "bg-surface-sunken text-ink-muted",
};
export const rowToneClass: Record<FormatTone, string> = {
  green: "bg-success-soft/60",
  amber: "bg-warning-soft/60",
  red: "bg-danger-soft/60",
  blue: "bg-info-soft/60",
  gray: "bg-surface-sunken/70",
};

/** "Purchase orders" → "purchase_orders" (as the server derives keys). */
export function slugKey(s: string, max = 40): string {
  let out = s
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .slice(0, max)
    .replace(/_+$/, "");
  if (!/^[a-z]/.test(out)) out = `f_${out}`.slice(0, max);
  return out;
}

/** Form input values → the JSON the API expects for one field. */
export function toApiValue(f: CustomField, raw: unknown): unknown {
  if (raw === undefined || raw === null) return null;
  if (typeof raw === "string" && raw.trim() === "") return null;
  if (f.field_type === "datetime" && typeof raw === "string") {
    const d = new Date(raw);
    return Number.isNaN(d.getTime()) ? raw : d.toISOString();
  }
  return raw;
}

/** `<input type="datetime-local">` value for a stored UTC time. */
export function toLocalDateTime(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** A copy of `list` with items `i` and `j` exchanged (unchanged when out of range). */
export function swap<T>(list: readonly T[], i: number, j: number): T[] {
  const out = [...list];
  if (i < 0 || j < 0 || i >= out.length || j >= out.length) return out;
  [out[i], out[j]] = [out[j]!, out[i]!];
  return out;
}

/** Form sections with only active fields; fields missing from the layout go in a final untitled section. */
export function sectionsOf(fields: CustomField[], layout: LayoutSection[]): LayoutSection[] {
  const active = fields.filter((f) => !f.archived_at);
  const has = (k: string) => active.some((f) => f.key === k);
  const placed = new Set(layout.flatMap((s) => s.fields));
  const extra = active.filter((f) => !placed.has(f.key)).map((f) => f.key);
  const list = layout.map((s) => ({ ...s, fields: s.fields.filter(has) }));
  if (extra.length) list.push({ title: null, columns: 2, fields: extra });
  return list.filter((s) => s.fields.length > 0);
}
