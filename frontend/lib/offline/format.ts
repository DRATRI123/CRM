import type { MessageKey } from "../i18n/en";
import type { Json } from "./merge";

/** The labels the lead and customer forms use, so a conflict names a field the way the form did. */
const CRM_FIELDS: Record<string, MessageKey> = {
  full_name: "crm.field.fullName",
  display_name: "crm.field.name",
  legal_name: "crm.field.legalName",
  company_name: "crm.field.companyName",
  title: "crm.field.title",
  email: "crm.field.email",
  phone: "crm.field.phone",
  source: "crm.field.source",
  estimated_value: "crm.field.value",
  owner_user_id: "crm.field.owner",
  tags: "crm.field.tags",
  status: "crm.field.status",
  kind: "crm.field.kind",
  website: "crm.field.website",
  tax_id: "crm.field.taxId",
  industry: "crm.field.industry",
};

/** Whether a queued change is to a lead or a customer (so the CRM form labels apply). */
export const isCrmPath = (path: string) => /^\/api\/v1\/(leads|customers)(\/|$)/.test(path);

/**
 * A field name as people read it. With a translator and a lead or customer change, the form's own
 * label; otherwise `estimated_value` → "Estimated value", `custom.region` → "Region".
 */
export function fieldLabel(field: string, t?: (key: MessageKey) => string, crm = false): string {
  const key = crm ? CRM_FIELDS[field] : undefined;
  if (key && t) return t(key);
  const last = field.split(".").pop() ?? field;
  const words = last.replace(/_/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

export function showValue(v: Json): string {
  if (v === null || v === "") return "—";
  if (Array.isArray(v)) return v.length ? v.map(showValue).join(", ") : "—";
  if (typeof v === "object") {
    const parts = Object.entries(v)
      .filter(([, x]) => x !== null && x !== "")
      .map(([k, x]) => `${fieldLabel(k)}: ${showValue(x)}`);
    return parts.length ? parts.join(" · ") : "—";
  }
  if (typeof v === "boolean") return v ? "✓" : "✗";
  return String(v);
}
