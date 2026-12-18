/**
 * Three-way merge of an edit made offline (`mine`, relative to `base`, the
 * record as the person saw it) with the record as it is on the server now
 * (`theirs`).
 *
 * Per field: unchanged on the server → mine wins; unchanged by me → theirs
 * stays; both changed to the same value → nothing to do; both changed
 * differently → a conflict the person decides. Plain objects (custom fields,
 * addresses) are merged key by key; arrays and scalars are compared whole.
 */

export type Json = null | boolean | number | string | Json[] | { [k: string]: Json };
export type Conflict = { field: string; base: Json; mine: Json; theirs: Json };
export type MergeResult = {
  /** The fields to send: mine where mine should win, plus objects made whole. */
  patch: Record<string, Json>;
  conflicts: Conflict[];
};

const NUMERIC = /^-?\d+(\.\d+)?$/;

function isPlainObject(v: unknown): v is Record<string, Json> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

/** Empty strings, null and missing are the same "no value"; 5 and "5.00" are the same number. */
export function normalize(v: unknown): Json {
  if (v === undefined || v === null || v === "") return null;
  if (typeof v === "string" && NUMERIC.test(v.trim())) return Number(v.trim());
  if (Array.isArray(v)) return v.map(normalize);
  if (isPlainObject(v)) {
    const out: Record<string, Json> = {};
    for (const k of Object.keys(v).sort()) {
      const n = normalize(v[k]);
      if (n !== null) out[k] = n;
    }
    return Object.keys(out).length ? out : null;
  }
  return v as Json;
}

export function same(a: unknown, b: unknown): boolean {
  return JSON.stringify(normalize(a)) === JSON.stringify(normalize(b));
}

export function merge(
  base: Record<string, unknown>,
  mine: Record<string, unknown>,
  theirs: Record<string, unknown>,
  prefix = "",
): MergeResult {
  const patch: Record<string, Json> = {};
  const conflicts: Conflict[] = [];
  for (const [field, m] of Object.entries(mine)) {
    if (field === "version") continue;
    const b = base[field];
    const t = theirs[field];
    const name = prefix + field;
    if (isPlainObject(m) && (isPlainObject(t) || t == null) && (isPlainObject(b) || b == null)) {
      const inner = merge((b as Record<string, unknown>) ?? {}, m, (t as Record<string, unknown>) ?? {}, `${name}.`);
      conflicts.push(...inner.conflicts);
      if (Object.keys(inner.patch).length || inner.conflicts.length) {
        // Send the whole object: the server's values with my changes on top.
        patch[field] = { ...((t as Record<string, Json>) ?? {}), ...inner.patch };
      }
      continue;
    }
    if (same(m, t)) continue; // already what I want
    if (same(t, b)) {
      patch[field] = (m ?? null) as Json; // only I changed it
      continue;
    }
    if (same(m, b)) continue; // only they changed it
    conflicts.push({ field: name, base: (b ?? null) as Json, mine: (m ?? null) as Json, theirs: (t ?? null) as Json });
  }
  return { patch, conflicts };
}

/** Apply the person's choices ("mine" or "theirs" per conflicting field) to a merge result. */
export function resolve(
  result: MergeResult,
  theirs: Record<string, unknown>,
  choices: Record<string, "mine" | "theirs">,
): Record<string, Json> {
  const patch: Record<string, Json> = structuredClone(result.patch);
  for (const c of result.conflicts) {
    if (choices[c.field] !== "mine") continue;
    const path = c.field.split(".");
    if (path.length === 1) {
      patch[c.field] = c.mine;
      continue;
    }
    // Nested: make sure the whole parent object is sent with this value set.
    const [top, ...rest] = path as [string, ...string[]];
    const parent: Record<string, Json> = isPlainObject(patch[top])
      ? (patch[top] as Record<string, Json>)
      : structuredClone(((theirs[top] as Record<string, Json>) ?? {}) as Record<string, Json>);
    let node = parent;
    for (const key of rest.slice(0, -1)) {
      if (!isPlainObject(node[key])) node[key] = {};
      node = node[key] as Record<string, Json>;
    }
    node[rest[rest.length - 1]!] = c.mine;
    patch[top] = parent;
  }
  return patch;
}
