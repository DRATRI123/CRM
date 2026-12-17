import type { AuditEntry } from "./api";
import type { MessageKey } from "./i18n";

/** Message key for an audit action, or undefined for actions without a friendly label. */
export function auditLabel(action: string): MessageKey | undefined {
  const known: Record<string, MessageKey> = {
    "company.created": "audit.company.created",
    "company.profile.updated": "audit.company.profile.updated",
    "company.branch.created": "audit.company.branch.created",
    "company.branch.updated": "audit.company.branch.updated",
    "company.branch.deleted": "audit.company.branch.deleted",
    "company.department.created": "audit.company.department.created",
    "company.department.updated": "audit.company.department.updated",
    "company.department.deleted": "audit.company.department.deleted",
    "company.member.updated": "audit.company.member.updated",
    "company.member.suspended": "audit.company.member.suspended",
    "company.member.reactivated": "audit.company.member.reactivated",
    "company.member.removed": "audit.company.member.removed",
    "company.member.roles_changed": "audit.company.member.roles_changed",
    "company.member.ownership_changed": "audit.company.member.ownership_changed",
    "company.invitation.created": "audit.company.invitation.created",
    "company.invitation.revoked": "audit.company.invitation.revoked",
    "company.invitation.accepted": "audit.company.invitation.accepted",
  };
  return known[action];
}

/** A short human subject for the entry ("Surat (SRT)", "priya@…"), from the recorded changes. */
export function auditSubject(e: AuditEntry): string | undefined {
  const c = e.changes as Record<string, unknown>;
  const pick = (k: string) => (typeof c[k] === "string" ? (c[k] as string) : undefined);
  const name = pick("name");
  const code = pick("code");
  if (name) return code ? `${name} (${code})` : name;
  return pick("email");
}

/** Field names changed by an update, for "changed name, phone". */
export function changedFields(e: AuditEntry): string[] {
  return Object.entries(e.changes)
    .filter(([, v]) => v && typeof v === "object" && "from" in (v as object) && "to" in (v as object))
    .map(([k]) => k);
}
