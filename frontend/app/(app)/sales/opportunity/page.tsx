"use client";

import { Suspense, useCallback, useState, type ReactNode } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, Building2, CalendarClock, Check, FileText, Pencil, Plus, Trash2, Trophy, UserRoundCog, X } from "lucide-react";

import { CustomFieldsCard } from "@/components/custom/entity-fields";
import { useMembers } from "@/components/crm/hooks";
import { OwnerSelect } from "@/components/crm/owner-select";
import { Timeline } from "@/components/crm/timeline";
import { usePipelines } from "@/components/sales/hooks";
import { LostDialog } from "@/components/sales/lost-dialog";
import { OpportunitySheet } from "@/components/sales/opportunity-sheet";
import { RecordDocuments } from "@/components/documents/document-row";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { PageHeader, SkeletonRows } from "@/components/ui/page";
import type { Opportunity, Paged, Quotation, SalesOrder } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { formatMoney } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { isPast, orderTone, quoteState, quoteTone, stageTone } from "@/lib/sales";
import { useResource } from "@/lib/use-resource";

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[130px_1fr] gap-3 py-2 text-[13px]">
      <dt className="text-ink-subtle">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  );
}

function BackLink() {
  const { t } = useI18n();
  return (
    <Link href="/sales/pipeline" className="mb-4 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
      <ArrowLeft className="size-3.5" aria-hidden />
      {t("nav.pipeline")}
    </Link>
  );
}

function OpportunityDetail() {
  const { t, locale, formatDate } = useI18n();
  const router = useRouter();
  const id = useSearchParams().get("id") ?? "";
  const { api, active, can } = useCompany();
  const fetcher = useCallback(() => api<Opportunity>(`/api/v1/opportunities/${id}`), [api, id]);
  const { data: o, error, loading, reload, setData } = useResource(active && id ? fetcher : null);
  const pipelines = usePipelines();
  const { members, nameOf } = useMembers();
  const quotesFetcher = useCallback(() => api<Paged<Quotation>>(`/api/v1/quotations?opportunity_id=${id}&per_page=50`), [api, id]);
  const quotes = useResource(active && id && can("sales.quotes.view") ? quotesFetcher : null);
  const ordersFetcher = useCallback(() => api<Paged<SalesOrder>>(`/api/v1/sales-orders?opportunity_id=${id}&per_page=50`), [api, id]);
  const orders = useResource(active && id && can("sales.orders.view") ? ordersFetcher : null);

  const [editing, setEditing] = useState(false);
  const [losing, setLosing] = useState<string | null>(null);
  const [assigning, setAssigning] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string>();

  const pipeline = pipelines.data?.find((p) => p.id === o?.pipeline_id);
  const stages = pipeline?.stages ?? [];

  const moveTo = async (stageId: string, lostReason?: string) => {
    if (!o) return;
    setBusy(true);
    setActionError(undefined);
    try {
      const updated = await api<Opportunity>(`/api/v1/opportunities/${o.id}/move`, {
        method: "POST",
        body: { version: o.version, stage_id: stageId, lost_reason: lostReason || undefined },
      });
      setData(() => updated);
    } catch (e) {
      setActionError(toFormErrors(e).form);
      void reload();
    } finally {
      setBusy(false);
    }
  };
  const pick = (stageId: string) => {
    const s = stages.find((x) => x.id === stageId);
    if (s?.kind === "lost") setLosing(stageId);
    else void moveTo(stageId);
  };

  const assign = async () => {
    if (!o || assigning === null) return;
    setBusy(true);
    setActionError(undefined);
    try {
      const updated = await api<Opportunity>(`/api/v1/opportunities/${o.id}/assign`, {
        method: "POST",
        body: { version: o.version, owner_user_id: assigning || null },
      });
      setAssigning(null);
      try {
        setData(() => updated);
        await api<Opportunity>(`/api/v1/opportunities/${o.id}`);
      } catch {
        router.push("/sales/pipeline");
      }
    } catch (e) {
      setActionError(toFormErrors(e).form);
      setAssigning(null);
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!o) return;
    setBusy(true);
    try {
      await api(`/api/v1/opportunities/${o.id}`, { method: "DELETE" });
      router.push("/sales/pipeline");
    } catch (e) {
      setActionError(toFormErrors(e).form);
      setDeleting(false);
    } finally {
      setBusy(false);
    }
  };

  if (error) {
    return (
      <>
        <BackLink />
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      </>
    );
  }
  if (loading && !o) {
    return (
      <Card>
        <SkeletonRows rows={4} />
      </Card>
    );
  }
  if (!o) return null;
  const money = (v: string) => formatMoney(locale, v, o.currency);
  const won = stages.find((s) => s.kind === "won");
  const lost = stages.find((s) => s.kind === "lost");
  const openStages = stages.filter((s) => s.kind === "open");
  const currentIdx = openStages.findIndex((s) => s.id === o.stage_id);
  const overdue = o.status === "open" && isPast(o.expected_close_date);

  return (
    <>
      <BackLink />
      <PageHeader
        eyebrow={
          <span className="flex items-center gap-2">
            <Badge tone={stageTone[o.status]}>{o.status === "open" ? o.stage_name : t(`sales.kind.${o.status}`)}</Badge>
            <span>{o.pipeline_name}</span>
          </span>
        }
        title={o.title}
        description={o.customer_name ?? o.lead_name ?? undefined}
        actions={
          <>
            {o.can_edit && o.status === "open" && won && (
              <Button variant="primary" onClick={() => void moveTo(won.id)} loading={busy}>
                <Trophy className="size-4" aria-hidden />
                {t("sales.opp.markWon")}
              </Button>
            )}
            {o.can_edit && o.status === "open" && lost && (
              <Button variant="secondary" onClick={() => setLosing(lost.id)}>
                <X className="size-4" aria-hidden />
                {t("sales.opp.markLost")}
              </Button>
            )}
            {o.can_edit && (
              <Button variant="secondary" onClick={() => setEditing(true)}>
                <Pencil className="size-4" aria-hidden />
                {t("common.edit")}
              </Button>
            )}
            {o.can_assign && (
              <Button variant="secondary" onClick={() => setAssigning(o.owner_user_id ?? "")} disabled={!members.length}>
                <UserRoundCog className="size-4" aria-hidden />
                {t("crm.assign.action")}
              </Button>
            )}
            {o.can_delete && (
              <Button variant="ghost" size="icon" onClick={() => setDeleting(true)} aria-label={t("sales.opp.delete")}>
                <Trash2 className="size-4" />
              </Button>
            )}
          </>
        }
      />
      {actionError && (
        <div className="mb-4">
          <Alert tone="danger">{actionError}</Alert>
        </div>
      )}

      <Card className="mb-4 p-4">
        <h2 className="sr-only">{t("sales.field.stage")}</h2>
        <ol className="flex gap-1.5 overflow-x-auto" aria-label={t("sales.field.stage")}>
          {openStages.map((s, i) => {
            const done = o.status === "won" || (o.status === "open" && i < currentIdx);
            const current = s.id === o.stage_id;
            return (
              <li key={s.id} className="min-w-28 flex-1">
                <button
                  type="button"
                  disabled={!o.can_edit || current || busy}
                  onClick={() => pick(s.id)}
                  aria-current={current ? "step" : undefined}
                  className={cn(
                    "flex h-10 w-full items-center justify-center gap-1.5 rounded-md border px-2 text-[12.5px] font-medium transition-colors",
                    current ? "border-accent bg-accent text-accent-ink" : done ? "border-accent/30 bg-accent-soft text-accent" : "border-border text-ink-muted hover:border-border-strong hover:text-ink",
                    "disabled:cursor-default",
                  )}
                >
                  {done && <Check className="size-3.5" aria-hidden />}
                  <span className="truncate">{s.name}</span>
                </button>
              </li>
            );
          })}
          {o.status !== "open" && (
            <li className="min-w-28 flex-1">
              <span className={cn("flex h-10 items-center justify-center rounded-md px-2 text-[12.5px] font-semibold", o.status === "won" ? "bg-success-soft text-success" : "bg-danger-soft text-danger")}>
                {o.stage_name}
              </span>
            </li>
          )}
        </ol>
        {o.status === "lost" && o.lost_reason && <p className="mt-3 text-[13px] text-ink-muted">{t("sales.opp.lostReason", { reason: o.lost_reason })}</p>}
      </Card>

      <div className="grid gap-4 lg:grid-cols-[minmax(0,5fr)_minmax(0,7fr)]">
        <div className="flex flex-col gap-4">
          <Card className="p-5">
            <div className="mb-3 grid grid-cols-2 gap-3">
              <div>
                <p className="text-[12px] text-ink-subtle">{t("sales.field.amount")}</p>
                <p className="mt-0.5 font-mono text-[22px] font-semibold tracking-tight tabular-nums">{money(o.amount)}</p>
              </div>
              <div>
                <p className="text-[12px] text-ink-subtle">{t("sales.field.weighted", { p: String(o.probability) })}</p>
                <p className="mt-0.5 font-mono text-[22px] font-semibold tracking-tight text-ink-muted tabular-nums">{money(o.weighted_amount)}</p>
              </div>
            </div>
            <dl className="divide-y divide-border">
              <Row label={t("sales.field.customer")}>
                {o.customer_id ? (
                  <Link className="inline-flex items-center gap-1.5 text-accent hover:underline" href={`/crm/customer?id=${o.customer_id}`}>
                    <Building2 className="size-3.5" aria-hidden />
                    {o.customer_name}
                  </Link>
                ) : (
                  "—"
                )}
              </Row>
              {o.lead_id && (
                <Row label={t("sales.field.lead")}>
                  <Link className="text-accent hover:underline" href={`/crm/lead?id=${o.lead_id}`}>
                    {o.lead_name}
                  </Link>
                </Row>
              )}
              <Row label={t("sales.field.closeDate")}>
                {o.expected_close_date ? (
                  <span className={cn("inline-flex items-center gap-1.5", overdue && "font-medium text-danger")}>
                    <CalendarClock className="size-3.5" aria-hidden />
                    {formatDate(new Date(`${o.expected_close_date}T00:00:00`))}
                    {overdue && ` · ${t("sales.opp.overdue")}`}
                  </span>
                ) : (
                  "—"
                )}
              </Row>
              {o.closed_at && <Row label={t("sales.field.closedAt")}>{formatDate(new Date(o.closed_at))}</Row>}
              <Row label={t("crm.field.owner")}>{o.owner_name ?? t("crm.owner.unassigned")}</Row>
              <Row label={t("sales.field.created")}>{formatDate(new Date(o.created_at))}</Row>
            </dl>
            {o.description && <p className="mt-3 border-t border-border pt-3 text-[13.5px] leading-6 whitespace-pre-wrap text-ink-muted">{o.description}</p>}
          </Card>

          <CustomFieldsCard entity="opportunity" record={o} />
          <RecordDocuments recordType="opportunity" recordId={o.id} />

          {(can("sales.quotes.view") || can("sales.orders.view")) && (
            <Card>
              <div className="flex items-center justify-between border-b border-border px-5 py-3">
                <h2 className="text-[14px] font-semibold">{t("sales.opp.documents")}</h2>
                {can("sales.quotes.create") && o.customer_id && (
                  <Link href={`/sales/quote?opportunity=${o.id}`} className="inline-flex items-center gap-1 text-[13px] font-medium text-accent hover:underline">
                    <Plus className="size-3.5" aria-hidden />
                    {t("sales.quote.new")}
                  </Link>
                )}
              </div>
              {!quotes.data?.data.length && !orders.data?.data.length ? (
                <p className="px-5 py-6 text-center text-[13px] text-ink-subtle">{o.customer_id ? t("sales.opp.noDocuments") : t("sales.opp.needsCustomer")}</p>
              ) : (
                <ul className="divide-y divide-border">
                  {quotes.data?.data.map((q) => (
                    <li key={q.id}>
                      <Link href={`/sales/quote?id=${q.id}`} className="flex items-center gap-3 px-5 py-2.5 text-[13px] hover:bg-surface-sunken/60">
                        <FileText className="size-4 text-ink-subtle" aria-hidden />
                        <span className="font-mono">{q.number}</span>
                        <Badge tone={quoteTone[quoteState(q)]}>{t(`sales.quote.status.${quoteState(q)}`)}</Badge>
                        <span className="ml-auto font-mono tabular-nums">{formatMoney(locale, q.total, q.currency)}</span>
                      </Link>
                    </li>
                  ))}
                  {orders.data?.data.map((so) => (
                    <li key={so.id}>
                      <Link href={`/sales/order?id=${so.id}`} className="flex items-center gap-3 px-5 py-2.5 text-[13px] hover:bg-surface-sunken/60">
                        <FileText className="size-4 text-accent" aria-hidden />
                        <span className="font-mono">{so.number}</span>
                        <Badge tone={orderTone[so.status]}>{t(`sales.order.status.${so.status}`)}</Badge>
                        <span className="ml-auto font-mono tabular-nums">{formatMoney(locale, so.total, so.currency)}</span>
                      </Link>
                    </li>
                  ))}
                </ul>
              )}
            </Card>
          )}
        </div>
        <Timeline opportunityId={o.id} canLog nameOf={nameOf} onChanged={() => void reload()} />
      </div>

      <OpportunitySheet
        open={editing}
        opportunity={o}
        onClose={() => setEditing(false)}
        onSaved={(u) => setData(() => u)}
        pipelines={pipelines.data ?? []}
        members={members}
      />
      <LostDialog
        pending={losing}
        onClose={() => setLosing(null)}
        onConfirm={(reason) => {
          const s = losing;
          setLosing(null);
          if (s) void moveTo(s, reason);
        }}
      />
      <Dialog
        open={assigning !== null}
        onClose={() => setAssigning(null)}
        title={t("crm.assign.owner")}
        footer={
          <>
            <Button variant="ghost" onClick={() => setAssigning(null)}>
              {t("common.cancel")}
            </Button>
            <Button variant="primary" onClick={() => void assign()} loading={busy}>
              {t("crm.assign.action")}
            </Button>
          </>
        }
      >
        <Field label={t("crm.field.owner")} htmlFor="assign-owner">
          <OwnerSelect id="assign-owner" value={assigning ?? ""} onChange={setAssigning} members={members} allowNone />
        </Field>
      </Dialog>
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        onConfirm={() => void remove()}
        title={t("sales.opp.delete")}
        description={t("sales.opp.deleteConfirm", { title: o.title })}
        confirmLabel={t("common.delete")}
        busy={busy}
      />
    </>
  );
}

export default function OpportunityPage() {
  return (
    <Suspense>
      <OpportunityDetail />
    </Suspense>
  );
}
