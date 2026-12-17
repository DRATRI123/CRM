import { ApiError } from "./api";

export type FormErrors = { form?: string; fields: Record<string, string> };

/** Turn an API error into a form-level message plus per-field messages. */
export function toFormErrors(e: unknown, fallback = "Something went wrong. Try again."): FormErrors {
  if (!(e instanceof ApiError)) return { form: fallback, fields: {} };
  if (e.code === "validation_failed" && e.details && typeof e.details === "object") {
    const fields: Record<string, string> = {};
    for (const [k, v] of Object.entries(e.details as Record<string, unknown>)) if (typeof v === "string") fields[k] = v;
    return { fields };
  }
  if (e.code === "network") return { form: "Cannot reach the server. Check your connection.", fields: {} };
  if (e.code === "rate_limited") return { form: "Too many attempts. Wait a few minutes and try again.", fields: {} };
  return { form: e.message, fields: {} };
}

/** Capitalise a server validation message for display after the field label. */
export function fieldMessage(label: string, msg: string | undefined): string | undefined {
  return msg ? `${label} ${msg}` : undefined;
}

/**
 * One sentence for an action that has no form to show field errors on
 * (a board move, a checkbox): the form message, else the first field's.
 */
export function actionError(e: unknown, fallback: string): string {
  const f = toFormErrors(e, fallback);
  if (f.form) return f.form;
  const first = Object.values(f.fields)[0];
  return first ? first.charAt(0).toUpperCase() + first.slice(1) + (/[.!?]$/.test(first) ? "" : ".") : fallback;
}
