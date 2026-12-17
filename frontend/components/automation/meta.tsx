"use client";

import { Badge } from "@/components/ui/badge";
import type { EntityKey, RunStatus, Workflow } from "@/lib/api";
import { runTone } from "@/lib/automation";
import { useI18n, type MessageKey } from "@/lib/i18n";

export function StateBadge({ w }: { w: Pick<Workflow, "is_active" | "published_version" | "has_draft_changes"> }) {
  const { t } = useI18n();
  if (w.published_version === null) return <Badge>{t("auto.state.draft")}</Badge>;
  return w.is_active ? (
    <Badge tone="success">{t("auto.state.live", { n: w.published_version })}</Badge>
  ) : (
    <Badge tone="warning">{t("auto.state.paused")}</Badge>
  );
}

export function triggerText(t: (k: MessageKey, v?: Record<string, string | number>) => string, entity: EntityKey, event: string, field?: string): string {
  const what = t(`auto.entity.${entity}` as MessageKey);
  const base = t(`auto.event.${event}` as MessageKey, { what });
  return field ? `${base} · ${field.startsWith("custom.") ? field.slice(7) : t(`auto.field.${field}` as MessageKey)}` : base;
}

export function RunBadge({ status }: { status: RunStatus }) {
  const { t } = useI18n();
  return <Badge tone={runTone[status]}>{t(`auto.run.${status}` as MessageKey)}</Badge>;
}
