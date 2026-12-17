"use client";

import { MemberAvatar } from "@/components/org/member-avatar";
import type { AuditEntry } from "@/lib/api";
import { auditLabel, auditSubject, changedFields } from "@/lib/audit";
import { useI18n } from "@/lib/i18n";

export function ActivityItem({ e }: { e: AuditEntry }) {
  const { t, formatRelative, formatDateTime } = useI18n();
  const label = auditLabel(e.action);
  const subject = auditSubject(e);
  const fields = changedFields(e);
  const actor = e.actor_name ?? t("activity.system");
  return (
    <li className="flex gap-3 px-5 py-3.5">
      <MemberAvatar name={actor} seed={e.actor_user_id ?? "system"} size="sm" />
      <div className="min-w-0 flex-1 text-[13.5px] leading-5">
        <span className="font-medium">{actor}</span>{" "}
        <span className="text-ink-muted">{label ? t(label) : e.action}</span>
        {subject && <span className="font-medium"> {subject}</span>}
        {fields.length > 0 && <div className="mt-0.5 truncate text-[12.5px] text-ink-subtle">{t("activity.changed", { fields: fields.join(", ") })}</div>}
      </div>
      <time dateTime={e.occurred_at} title={formatDateTime(new Date(e.occurred_at))} className="shrink-0 text-[12px] text-ink-subtle">
        {formatRelative(new Date(e.occurred_at))}
      </time>
    </li>
  );
}
