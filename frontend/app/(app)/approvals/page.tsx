"use client";

import { Suspense, useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Check, CircleDashed, Clock, ExternalLink, Stamp, X } from "lucide-react";

import { Pager } from "@/components/crm/pager";
import { ENTITY_META } from "@/components/custom/entity-fields";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Tabs } from "@/components/ui/tabs";
import type { Approval, ApprovalPage } from "@/lib/api";
import { approvalTone, recordHref } from "@/lib/automation";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

type Box = "mine" | "decided" | "all";

export default function ApprovalsPage() {
  return (
    <Suspense>
      <Inbox />
    </Suspense>
  );
}

function Inbox() {
  const { t } = useI18n();
  const { api, active } = useCompany();
  const router = useRouter();
  const focus = useSearchParams().get("id");
  const [box, setBox] = useState<Box>("mine");
  const [page, setPage] = useState(1);
  const fetcher = useCallback(() => api<ApprovalPage>(`/api/v1/approvals${query({ box, page, per_page: 20 })}`), [api, box, page]);
  const res = useResource(active ? fetcher : null);
  const d = res.data;
  // An emailed link opens that request on its own.
  const focusFetcher = useCallback(() => api<Approval>(`/api/v1/approvals/${focus}`), [api, focus]);
  const focused = useResource(active && focus ? focusFetcher : null);
  const [deciding, setDeciding] = useState<{ a: Approval; decision: "approved" | "rejected" } | null>(null);

  const after = () => {
    void res.reload();
    if (focus) void focused.reload();
  };

  return (
    <>
      <PageHeader eyebrow={t("nav.section.workspace")} title={t("nav.approvals")} description={t("appr.subtitle")} />
      {focus && (
        <div className="mb-6">
          {focused.error ? (
            <Alert tone="danger">{toFormErrors(focused.error).form}</Alert>
          ) : focused.data ? (
            <div className="rounded-xl ring-2 ring-accent/30">
              <ApprovalCard a={focused.data} onDecide={(decision) => setDeciding({ a: focused.data!, decision })} />
            </div>
          ) : (
            <Card>
              <SkeletonRows rows={2} />
            </Card>
          )}
          <button type="button" className="mt-2 text-[12.5px] text-ink-muted hover:text-ink" onClick={() => router.replace("/approvals")}>
            {t("appr.showAll")}
          </button>
        </div>
      )}
      <Tabs
        className="mb-4"
        label={t("appr.boxes")}
        value={box}
        onChange={(b) => {
          setBox(b);
          setPage(1);
        }}
        items={[
          { key: "mine", label: t("appr.box.mine"), count: d?.waiting_for_me },
          { key: "decided", label: t("appr.box.decided") },
          ...(d?.can_view_all ? [{ key: "all" as const, label: t("appr.box.all") }] : []),
        ]}
      />
      {res.error ? (
        <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
      ) : !d ? (
        <Card>
          <SkeletonRows rows={3} />
        </Card>
      ) : d.data.length === 0 ? (
        <Card>
          <EmptyState icon={Stamp} title={t(box === "mine" ? "appr.empty.mine" : "appr.empty.other")} description={t(box === "mine" ? "appr.empty.mineHint" : "appr.empty.otherHint")} />
        </Card>
      ) : (
        <>
          <ul className="flex flex-col gap-3">
            {d.data.map((a) => (
              <li key={a.id}>
                <ApprovalCard a={a} onDecide={(decision) => setDeciding({ a, decision })} />
              </li>
            ))}
          </ul>
          <div className="mt-4">
            <Pager page={d.page} perPage={d.per_page} total={d.total} onPage={setPage} />
          </div>
        </>
      )}
      {deciding && (
        <DecideDialog
          a={deciding.a}
          decision={deciding.decision}
          onClose={() => setDeciding(null)}
          onDone={() => {
            setDeciding(null);
            after();
          }}
        />
      )}
    </>
  );
}

function ApprovalCard({ a, onDecide }: { a: Approval; onDecide: (d: "approved" | "rejected") => void }) {
  const { t, formatRelative, formatDateTime } = useI18n();
  const { can } = useCompany();
  const Icon = ENTITY_META[a.record_type].icon;
  const waitingOnOthers = a.status === "pending" && !a.my_turn;
  return (
    <Card className="p-4">
      <div className="flex flex-wrap items-start gap-x-4 gap-y-3">
        <span className="grid size-9 shrink-0 place-items-center rounded-md bg-saffron-soft text-saffron">
          <Stamp className="size-[18px]" aria-hidden />
        </span>
        <div className="min-w-0 flex-1 basis-60">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="text-[15px] font-semibold">{a.title}</h2>
            <Badge tone={approvalTone[a.status]}>{t(`appr.status.${a.status}` as MessageKey)}</Badge>
          </div>
          <p className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-1 text-[12.5px] text-ink-muted">
            <Link href={recordHref(a.record_type, a.record_id)} className="inline-flex items-center gap-1 hover:text-ink">
              <Icon className="size-3.5" aria-hidden />
              {a.record_label || t(ENTITY_META[a.record_type].label)}
              <ExternalLink className="size-3" aria-hidden />
            </Link>
            <span aria-hidden>·</span>
            {can("automation.workflows.view") ? (
              <Link href={`/automation/run?id=${a.run_id}`} className="hover:text-ink">
                {a.workflow_name}
              </Link>
            ) : (
              <span>{a.workflow_name}</span>
            )}
            <span aria-hidden>·</span>
            <span>{formatRelative(new Date(a.created_at))}</span>
          </p>
          {a.details && <p className="mt-2 text-[13.5px] whitespace-pre-line">{a.details}</p>}
        </div>
        {a.my_turn && (
          <div className="flex gap-2">
            <Button size="sm" onClick={() => onDecide("rejected")}>
              <X className="size-4" aria-hidden />
              {t("appr.reject")}
            </Button>
            <Button size="sm" variant="primary" onClick={() => onDecide("approved")}>
              <Check className="size-4" aria-hidden />
              {t("appr.approve")}
            </Button>
          </div>
        )}
      </div>
      <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2 border-t border-border pt-3 text-[12.5px]">
        <span className="text-ink-subtle">{t(`appr.mode.${a.mode}` as MessageKey)}</span>
        <ol className="flex flex-wrap items-center gap-1.5">
          {a.approvers.map((p) => (
            <li
              key={p.user_id}
              title={p.comment ?? undefined}
              className={cn(
                "inline-flex h-7 items-center gap-1.5 rounded-full border px-2.5",
                p.decision === "approved" && "border-success/40 bg-success-soft text-success",
                p.decision === "rejected" && "border-danger/40 bg-danger-soft text-danger",
                !p.decision && "border-border text-ink-muted",
              )}
            >
              {p.decision === "approved" ? <Check className="size-3.5" aria-hidden /> : p.decision === "rejected" ? <X className="size-3.5" aria-hidden /> : <CircleDashed className="size-3.5" aria-hidden />}
              {a.mode === "sequence" && <span className="font-mono text-[10.5px]">{p.position + 1}</span>}
              {p.name}
              <span className="sr-only">{p.decision ? t(`appr.status.${p.decision}` as MessageKey) : t("appr.undecided")}</span>
            </li>
          ))}
        </ol>
        {a.status === "pending" && a.expires_at && (
          <span className="ml-auto inline-flex items-center gap-1 text-ink-subtle">
            <Clock className="size-3.5" aria-hidden />
            {t("appr.expires", { when: formatDateTime(new Date(a.expires_at)) })}
          </span>
        )}
        {waitingOnOthers && <span className="w-full text-ink-subtle">{t("appr.waitingOthers")}</span>}
      </div>
      {a.approvers.some((p) => p.comment) && (
        <ul className="mt-2 flex flex-col gap-1 text-[12.5px] text-ink-muted">
          {a.approvers
            .filter((p) => p.comment)
            .map((p) => (
              <li key={p.user_id}>
                <span className="font-medium text-ink">{p.name}:</span> {p.comment}
              </li>
            ))}
        </ul>
      )}
    </Card>
  );
}

function DecideDialog({ a, decision, onClose, onDone }: { a: Approval; decision: "approved" | "rejected"; onClose: () => void; onDone: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [comment, setComment] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  useEffect(() => setError(undefined), [decision]);
  const submit = async () => {
    setBusy(true);
    setError(undefined);
    try {
      await api<Approval>(`/api/v1/approvals/${a.id}/decide`, { method: "POST", body: { decision, comment: comment.trim() || null } });
      onDone();
    } catch (e) {
      setError(actionError(e, t("auto.error")));
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onClose={onClose}
      title={t(decision === "approved" ? "appr.approveTitle" : "appr.rejectTitle", { title: a.title })}
      description={t(decision === "approved" ? "appr.approveHint" : "appr.rejectHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("auto.cancel")}
          </Button>
          <Button variant={decision === "approved" ? "primary" : "danger"} loading={busy} onClick={submit}>
            {t(decision === "approved" ? "appr.approve" : "appr.reject")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3 p-5">
        {error && <Alert tone="danger">{error}</Alert>}
        <Field label={t("appr.comment")} htmlFor="appr-comment" hint={t("appr.commentHint")}>
          <textarea
            id="appr-comment"
            rows={3}
            maxLength={1000}
            value={comment}
            onChange={(e) => setComment(e.target.value)}
            className="w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]"
          />
        </Field>
      </div>
    </Dialog>
  );
}
