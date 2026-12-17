"use client";

import { Suspense, useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useSearchParams } from "next/navigation";
import { ArrowLeft, Ban, Check, CircleDashed, ExternalLink, Hourglass, RotateCcw, SkipForward, X } from "lucide-react";

import { STEP_ICON } from "@/components/automation/builder";
import { RunBadge } from "@/components/automation/meta";
import { ENTITY_META } from "@/components/custom/entity-fields";
import { Badge } from "@/components/ui/badge";
import { Button, buttonClass } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { SkeletonRows } from "@/components/ui/page";
import type { StepLog, WorkflowRunDetail } from "@/lib/api";
import { isOpen, logTone, recordHref } from "@/lib/automation";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

export default function RunPage() {
  return (
    <Suspense>
      <RunScreen />
    </Suspense>
  );
}

function RunScreen() {
  const { t, formatDateTime, formatRelative } = useI18n();
  const params = useSearchParams();
  const id = params.get("id") ?? "";
  const unmatched = params.get("unmatched") === "1";
  const { api, active, can } = useCompany();
  const allowed = can("automation.workflows.view");
  const fetcher = useCallback(() => api<WorkflowRunDetail>(`/api/v1/workflow-runs/${id}`), [api, id]);
  const res = useResource(active && allowed && id ? fetcher : null);
  const r = res.data;
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string>();
  const { reload } = res;
  const moving = r && (r.status === "queued" || r.status === "running");

  // Follow the run while the worker picks it up.
  useEffect(() => {
    if (!moving) return;
    const h = window.setInterval(() => void reload(), 1500);
    return () => window.clearInterval(h);
  }, [moving, reload]);

  const act = async (what: "retry" | "cancel") => {
    setBusy(what);
    setError(undefined);
    try {
      const next = await api<WorkflowRunDetail>(`/api/v1/workflow-runs/${id}/${what}`, { method: "POST", body: {} });
      res.setData(() => next);
    } catch (e) {
      setError(actionError(e, t("auto.error")));
    } finally {
      setBusy(null);
    }
  };

  if (!allowed) return <Alert tone="info">{t("auto.noAccess")}</Alert>;
  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!r)
    return (
      <Card>
        <SkeletonRows rows={5} />
      </Card>
    );

  const byStep = new Map<number, StepLog[]>();
  for (const l of r.logs) byStep.set(l.step_index, [...(byStep.get(l.step_index) ?? []), l]);
  const meta = ENTITY_META[r.record_type];

  return (
    <>
      <Link href={`/automation/workflow?id=${r.workflow_id}`} className="mb-3 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
        <ArrowLeft className="size-4" aria-hidden />
        {r.workflow_name}
      </Link>
      <div className="mb-5 flex flex-wrap items-start gap-x-4 gap-y-3">
        <div className="min-w-0 flex-1 basis-64">
          <div className="flex flex-wrap items-center gap-2">
            <h1 className="truncate text-[22px] font-semibold tracking-[-0.015em]">{r.record_label || t(meta.label)}</h1>
            <RunBadge status={r.status} />
            <Badge>v{r.version}</Badge>
          </div>
          <p className="mt-0.5 text-[13px] text-ink-muted">
            {r.event === "test" ? t("auto.run.testRun") : t(`auto.event.${r.event}` as MessageKey, { what: t(`auto.entity.${r.record_type}` as MessageKey) })} ·{" "}
            {formatDateTime(new Date(r.created_at))}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Link href={recordHref(r.record_type, r.record_id)} className={buttonClass("secondary", "sm")}>
            <ExternalLink className="size-4" aria-hidden />
            {t("auto.run.openRecord")}
          </Link>
          {r.can_manage && r.status === "failed" && (
            <Button size="sm" variant="primary" loading={busy === "retry"} onClick={() => act("retry")}>
              <RotateCcw className="size-4" aria-hidden />
              {t("auto.run.retry")}
            </Button>
          )}
          {r.can_manage && isOpen(r.status) && (
            <Button size="sm" loading={busy === "cancel"} onClick={() => act("cancel")}>
              <Ban className="size-4" aria-hidden />
              {t("auto.run.cancel")}
            </Button>
          )}
        </div>
      </div>
      <div className="mb-4 flex flex-col gap-2">
        {error && <Alert tone="danger">{error}</Alert>}
        {unmatched && <Alert tone="info">{t("auto.test.unmatched")}</Alert>}
        {r.status === "failed" && r.last_error && <Alert tone="danger">{t("auto.run.failedAt", { n: r.next_step + 1, error: r.last_error })}</Alert>}
        {r.status === "retrying" && <Alert tone="info">{t("auto.run.retryingAt", { when: formatRelative(new Date(r.next_attempt_at)), n: r.attempts })}</Alert>}
        {r.status === "waiting" && <Alert tone="info">{t("auto.run.waitingUntil", { when: formatDateTime(new Date(r.next_attempt_at)) })}</Alert>}
      </div>
      <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_300px]">
        <ol className="flex flex-col gap-3">
          {r.steps.map((s, i) => {
            const logs = byStep.get(i) ?? [];
            const last = logs[logs.length - 1];
            const Icon = STEP_ICON[s.type];
            const state = last?.status ?? (i === r.next_step && isOpen(r.status) ? "current" : "pending");
            const Mark = { succeeded: Check, failed: X, skipped: SkipForward, waiting: Hourglass, current: CircleDashed, pending: CircleDashed }[state];
            return (
              <li key={s.id} className="flex gap-3">
                <span
                  className={cn(
                    "mt-3 grid size-6 shrink-0 place-items-center rounded-full border",
                    state === "succeeded" && "border-success bg-success-soft text-success",
                    state === "failed" && "border-danger bg-danger-soft text-danger",
                    state === "waiting" && "border-saffron bg-saffron-soft text-saffron",
                    (state === "skipped" || state === "pending") && "border-border text-ink-subtle",
                    state === "current" && "border-info text-info",
                  )}
                  aria-hidden
                >
                  <Mark className="size-3.5" />
                </span>
                <Card className={cn("min-w-0 flex-1 p-3", state === "pending" && "opacity-60")}>
                  <div className="flex items-center gap-2">
                    <Icon className="size-4 shrink-0 text-ink-muted" aria-hidden />
                    <span className="text-[13.5px] font-medium">
                      {t("auto.step.n", { n: i + 1 })} · {t(`auto.step.${s.type}` as MessageKey)}
                    </span>
                    {last && <Badge tone={logTone[last.status]}>{t(`auto.log.${last.status}` as MessageKey)}</Badge>}
                    {!last && state === "pending" && <span className="text-[12px] text-ink-subtle">{t(r.status === "succeeded" || r.status === "cancelled" ? "auto.log.notRun" : "auto.log.pending")}</span>}
                  </div>
                  {logs.length > 0 && (
                    <ul className="mt-2 flex flex-col gap-1">
                      {logs.map((l) => (
                        <li key={l.id} className="flex flex-wrap items-baseline gap-x-2 text-[12.5px]">
                          {logs.length > 1 && <span className="font-mono text-[11px] text-ink-subtle">#{l.attempt}</span>}
                          <span className={cn(l.status === "failed" ? "text-danger" : "text-ink-muted")}>{l.message}</span>
                          <span className="ml-auto font-mono text-[11px] text-ink-subtle tabular-nums">
                            {formatRelative(new Date(l.created_at))} · {l.duration_ms} ms
                          </span>
                        </li>
                      ))}
                    </ul>
                  )}
                </Card>
              </li>
            );
          })}
        </ol>
        <Card className="h-fit p-4">
          <h2 className="mb-2 text-[13px] font-semibold">{t("auto.run.snapshot")}</h2>
          <p className="mb-3 text-[12px] text-ink-subtle">{t("auto.run.snapshotHint")}</p>
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1.5 text-[12.5px]">
            {Object.entries(r.payload)
              .filter(([k, v]) => k !== "id" && k !== "custom" && !k.endsWith("_user_id") && v !== null && v !== "" && !(Array.isArray(v) && v.length === 0))
              .map(([k, v]) => (
                <div key={k} className="contents">
                  <dt className="text-ink-subtle">{t(`auto.field.${k}` as MessageKey)}</dt>
                  <dd className="min-w-0 truncate">{Array.isArray(v) ? v.join(", ") : String(v)}</dd>
                </div>
              ))}
            {Object.entries((r.payload.custom ?? {}) as Record<string, unknown>)
              .filter(([, v]) => v !== null && v !== "")
              .map(([k, v]) => (
                <div key={`c-${k}`} className="contents">
                  <dt className="font-mono text-ink-subtle">{k}</dt>
                  <dd className="min-w-0 truncate">{Array.isArray(v) ? v.join(", ") : typeof v === "object" ? JSON.stringify(v) : String(v)}</dd>
                </div>
              ))}
          </dl>
        </Card>
      </div>
    </>
  );
}
