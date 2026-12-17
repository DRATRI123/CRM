"use client";

import { useCallback, useEffect, useState, type DragEvent, type ReactNode } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { ArrowRightLeft, CalendarClock, KanbanSquare, Plus, Search } from "lucide-react";

import { CustomListControls, CustomRowValues, useCustomListState } from "@/components/custom/entity-fields";
import { useMembers } from "@/components/crm/hooks";
import { MemberAvatar } from "@/components/org/member-avatar";
import { usePipelines } from "@/components/sales/hooks";
import { LostDialog } from "@/components/sales/lost-dialog";
import { OpportunitySheet } from "@/components/sales/opportunity-sheet";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { Board, Opportunity, Stage } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { formatMoney } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { afterIdFor, isPast } from "@/lib/sales";
import { useResource } from "@/lib/use-resource";

type Drop = { stageId: string; index: number };
type PendingMove = { opp: Opportunity; stageId: string; index: number };

export default function PipelineBoardPage() {
  const { t, locale } = useI18n();
  const router = useRouter();
  const { api, active, can } = useCompany();
  const allowed = can("sales.opportunities.view");
  const pipelines = usePipelines();
  const { members } = useMembers();
  const [pipelineId, setPipelineId] = useState("");
  const [who, setWho] = useState<"all" | "mine">("all");
  const [q, setQ] = useState("");
  const [debounced, setDebounced] = useState("");
  useEffect(() => {
    const h = setTimeout(() => setDebounced(q.trim()), 250);
    return () => clearTimeout(h);
  }, [q]);

  const cl = useCustomListState("opportunity");
  const fetcher = useCallback(
    () => api<Board>(`/api/v1/opportunities/board${query({ pipeline_id: pipelineId, owner: who === "mine" ? "me" : undefined, q: debounced, custom: cl.param })}`),
    [api, pipelineId, who, debounced, cl.param],
  );
  const board = useResource(active && allowed ? fetcher : null);
  const [dragging, setDragging] = useState<Opportunity | null>(null);
  const [drop, setDrop] = useState<Drop | null>(null);
  const [error, setError] = useState<string>();
  const [creating, setCreating] = useState<{ stage_id?: string } | null>(null);
  const [moving, setMoving] = useState<Opportunity | null>(null);
  const [losing, setLosing] = useState<PendingMove | null>(null);

  const b = board.data;
  const stages = b?.pipeline.stages ?? [];
  const stageOf = (id: string) => stages.find((s) => s.id === id);
  const money = (v: string, c = b?.currency ?? "INR") => formatMoney(locale, v, c);

  const move = async (opp: Opportunity, stageId: string, index: number, lostReason?: string) => {
    if (!b) return;
    const col = b.columns.find((c) => c.stage_id === stageId);
    if (!col) return;
    const ids = col.items.filter((x) => x.id !== opp.id).map((x) => x.id);
    const after = afterIdFor(ids, index);
    const before = b.columns.find((c) => c.stage_id === opp.stage_id)?.items.filter((x) => x.id !== opp.id) ?? [];
    const sameSpot = stageId === opp.stage_id && afterIdFor(before.map((x) => x.id), b.columns.find((c) => c.stage_id === stageId)!.items.findIndex((x) => x.id === opp.id)) === after;
    if (sameSpot) return;
    const target = stageOf(stageId);
    if (target?.kind === "lost" && lostReason === undefined) {
      setLosing({ opp, stageId, index });
      return;
    }
    setError(undefined);
    // Optimistic: show the card where it was dropped.
    board.setData((prev) =>
      prev && {
        ...prev,
        columns: prev.columns.map((c) => {
          const items = c.items.filter((x) => x.id !== opp.id);
          if (c.stage_id === stageId) items.splice(Math.min(index, items.length), 0, { ...opp, stage_id: stageId });
          return { ...c, items };
        }),
      },
    );
    try {
      await api<Opportunity>(`/api/v1/opportunities/${opp.id}/move`, {
        method: "POST",
        body: { version: opp.version, stage_id: stageId, after_id: after, lost_reason: lostReason || undefined },
      });
    } catch (ex) {
      setError(toFormErrors(ex).form ?? t("sales.board.moveFailed"));
    } finally {
      await board.reload();
    }
  };

  const onCardOver = (e: DragEvent, stageId: string, index: number) => {
    if (!dragging) return;
    e.preventDefault();
    e.stopPropagation();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const below = e.clientY > r.top + r.height / 2;
    setDrop({ stageId, index: index + (below ? 1 : 0) });
  };

  const filtered = !!(debounced || who === "mine");

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.sales")}
        title={t("nav.pipeline")}
        description={t("sales.board.subtitle")}
        actions={
          b?.can_create && (
            <Button variant="primary" onClick={() => setCreating({})}>
              <Plus className="size-4" aria-hidden />
              {t("sales.opp.new")}
            </Button>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("sales.noAccess")}</Alert>
      ) : (
        <>
          <div className="mb-4 flex flex-col gap-3 lg:flex-row lg:items-center lg:justify-between">
            <div className="flex flex-wrap items-center gap-2">
              <Tabs<"all" | "mine">
                value={who}
                onChange={setWho}
                label={t("sales.board.whose")}
                items={[
                  { key: "all", label: t("sales.board.everyone") },
                  { key: "mine", label: t("sales.board.mine") },
                ]}
              />
              {(pipelines.data?.filter((p) => p.is_active).length ?? 0) > 1 && (
                <Select aria-label={t("sales.field.pipeline")} value={pipelineId || b?.pipeline.id || ""} onChange={(e) => setPipelineId(e.target.value)} className="h-8 w-48 text-[13px]">
                  {pipelines.data
                    ?.filter((p) => p.is_active)
                    .map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                </Select>
              )}
              <CustomListControls state={cl} members={members} />
            </div>
            <div className="relative lg:w-72">
              <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
              <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("sales.board.search")} aria-label={t("sales.board.search")} className="pl-9" />
            </div>
          </div>
          {error && (
            <div className="mb-3">
              <Alert tone="danger">{error}</Alert>
            </div>
          )}
          {board.error ? (
            <Alert tone="danger">{toFormErrors(board.error).form}</Alert>
          ) : !b ? (
            <div className="flex gap-3 overflow-hidden">
              {Array.from({ length: 5 }, (_, i) => (
                <div key={i} className="h-72 w-72 shrink-0 animate-pulse rounded-lg bg-surface-sunken" />
              ))}
            </div>
          ) : b.columns.every((c) => c.count === 0) && !filtered ? (
            <EmptyState
              icon={KanbanSquare}
              title={t("sales.board.empty")}
              description={t("sales.board.emptyHint")}
              action={
                b.can_create && (
                  <Button variant="primary" onClick={() => setCreating({})}>
                    <Plus className="size-4" aria-hidden />
                    {t("sales.opp.new")}
                  </Button>
                )
              }
            />
          ) : (
            <div
              className="-mx-4 flex snap-x snap-mandatory gap-3 overflow-x-auto px-4 pb-4 sm:-mx-6 sm:px-6 lg:snap-none"
              role="list"
              aria-label={t("sales.board.label")}
            >
              {b.columns.map((col) => {
                const s = stageOf(col.stage_id);
                if (!s) return null;
                const items = col.items;
                const visible = dragging ? items.filter((x) => x.id !== dragging.id) : items;
                return (
                  <section
                    key={col.stage_id}
                    role="listitem"
                    aria-label={s.name}
                    onDragOver={(e) => {
                      if (!dragging) return;
                      e.preventDefault();
                      if (!drop || drop.stageId !== s.id) setDrop({ stageId: s.id, index: visible.length });
                    }}
                    onDrop={(e) => {
                      e.preventDefault();
                      const d = drop;
                      const o = dragging;
                      setDragging(null);
                      setDrop(null);
                      if (o && d) void move(o, d.stageId, d.index);
                    }}
                    className={cn(
                      "flex max-h-[calc(100dvh-15rem)] min-h-64 w-[82vw] shrink-0 snap-start flex-col rounded-lg border border-border bg-surface-sunken/50 sm:w-72",
                      drop?.stageId === s.id && "border-accent/50 bg-accent-soft/30",
                    )}
                  >
                    <header className="flex items-start justify-between gap-2 border-b border-border px-3 py-2.5">
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <h2 className="truncate text-[13.5px] font-semibold">{s.name}</h2>
                          <span className="rounded-sm bg-surface-raised px-1.5 font-mono text-[11px] text-ink-muted tabular-nums">{col.count}</span>
                        </div>
                        <p className="mt-0.5 font-mono text-[12px] text-ink-subtle tabular-nums">
                          {money(col.total)}
                          {s.kind === "open" && ` · ${s.probability}%`}
                          {s.kind !== "open" && ` · ${t("sales.board.last30")}`}
                        </p>
                      </div>
                      {s.kind === "open" && b.can_create && (
                        <Button variant="ghost" size="icon" className="size-7" onClick={() => setCreating({ stage_id: s.id })} aria-label={t("sales.board.addTo", { stage: s.name })}>
                          <Plus className="size-4" aria-hidden />
                        </Button>
                      )}
                    </header>
                    <ol className="flex flex-1 flex-col gap-2 overflow-y-auto p-2">
                      {visible.map((o, i) => (
                        <li key={o.id} onDragOver={(e) => onCardOver(e, s.id, i)}>
                          {drop?.stageId === s.id && drop.index === i && dragging && <DropMarker />}
                          <Card
                            o={o}
                            stage={s}
                            money={money}
                            draggable={o.can_edit}
                            onDragStart={() => setDragging(o)}
                            onDragEnd={() => {
                              setDragging(null);
                              setDrop(null);
                            }}
                            onMove={() => setMoving(o)}
                            extra={<CustomRowValues columns={cl.columns} data={o.custom_data} members={members} className="mt-1.5" />}
                          />
                        </li>
                      ))}
                      {drop?.stageId === s.id && drop.index >= visible.length && dragging && <DropMarker />}
                      {visible.length === 0 && !dragging && <li className="py-6 text-center text-[12.5px] text-ink-subtle">{t("sales.board.emptyColumn")}</li>}
                    </ol>
                  </section>
                );
              })}
            </div>
          )}
        </>
      )}
      <OpportunitySheet
        open={!!creating}
        opportunity={null}
        preset={creating ?? undefined}
        onClose={() => setCreating(null)}
        onSaved={(o) => router.push(`/sales/opportunity?id=${o.id}`)}
        pipelines={pipelines.data ?? []}
        members={members}
      />
      <MoveDialog
        opp={moving}
        stages={stages}
        onClose={() => setMoving(null)}
        onMove={(o, stageId) => {
          setMoving(null);
          void move(o, stageId, 0);
        }}
      />
      <LostDialog
        pending={losing}
        onClose={() => setLosing(null)}
        onConfirm={(reason) => {
          const p = losing;
          setLosing(null);
          if (p) void move(p.opp, p.stageId, p.index, reason);
        }}
      />
    </>
  );
}

function DropMarker() {
  return <div className="mb-2 h-0.5 rounded-full bg-accent" aria-hidden />;
}

function Card({
  o,
  stage,
  money,
  draggable,
  onDragStart,
  onDragEnd,
  onMove,
  extra,
}: {
  o: Opportunity;
  stage: Stage;
  money: (v: string, c?: string) => string;
  draggable: boolean;
  onDragStart: () => void;
  onDragEnd: () => void;
  onMove: () => void;
  extra?: ReactNode;
}) {
  const { t, formatRelative } = useI18n();
  const overdue = stage.kind === "open" && isPast(o.expected_close_date);
  return (
    <article
      draggable={draggable}
      onDragStart={(e) => {
        e.dataTransfer.effectAllowed = "move";
        e.dataTransfer.setData("text/plain", o.id);
        onDragStart();
      }}
      onDragEnd={onDragEnd}
      className={cn(
        "group relative rounded-md border border-border bg-surface-raised p-3 shadow-card transition-shadow hover:border-border-strong",
        draggable && "cursor-grab active:cursor-grabbing",
      )}
    >
      <Link href={`/sales/opportunity?id=${o.id}`} className="block text-[13.5px] leading-5 font-medium after:absolute after:inset-0 focus-visible:outline-none">
        {o.title}
      </Link>
      <p className="mt-0.5 truncate text-[12.5px] text-ink-subtle">{o.customer_name ?? o.lead_name ?? t("sales.opp.noCustomer")}</p>
      {extra}
      <div className="mt-2.5 flex items-center justify-between gap-2">
        <span className="font-mono text-[13px] font-medium tabular-nums">{money(o.amount, o.currency)}</span>
        <div className="flex items-center gap-1.5">
          {o.expected_close_date && stage.kind === "open" && (
            <Badge tone={overdue ? "danger" : "neutral"} title={t("sales.field.closeDate")}>
              <CalendarClock className="size-3" aria-hidden />
              {o.expected_close_date.slice(5)}
            </Badge>
          )}
          {o.owner_name && <MemberAvatar name={o.owner_name} seed={o.owner_user_id ?? o.owner_name} size="sm" />}
        </div>
      </div>
      {o.status === "lost" && o.lost_reason && <p className="mt-2 line-clamp-2 text-[12px] text-ink-muted">{o.lost_reason}</p>}
      {o.last_activity_at && stage.kind === "open" && (
        <p className="mt-1.5 text-[11.5px] text-ink-subtle">{t("crm.lastActivity", { when: formatRelative(new Date(o.last_activity_at)) })}</p>
      )}
      {o.can_edit && (
        <Button
          variant="ghost"
          size="icon"
          onClick={onMove}
          className="absolute top-1.5 right-1.5 z-10 size-7 opacity-100 focus-visible:opacity-100 lg:opacity-0 lg:group-hover:opacity-100"
          aria-label={t("sales.board.moveCard", { title: o.title })}
        >
          <ArrowRightLeft className="size-3.5" aria-hidden />
        </Button>
      )}
    </article>
  );
}

/** Keyboard- and touch-friendly alternative to dragging. */
function MoveDialog({ opp, stages, onClose, onMove }: { opp: Opportunity | null; stages: Stage[]; onClose: () => void; onMove: (o: Opportunity, stageId: string) => void }) {
  const { t } = useI18n();
  return (
    <Dialog open={!!opp} onClose={onClose} title={t("sales.board.moveTitle")} description={opp?.title}>
      <div className="flex flex-col gap-1.5" role="radiogroup" aria-label={t("sales.field.stage")}>
        {stages.map((s) => (
          <button
            key={s.id}
            type="button"
            role="radio"
            aria-checked={opp?.stage_id === s.id}
            disabled={opp?.stage_id === s.id}
            onClick={() => opp && onMove(opp, s.id)}
            className={cn(
              "flex items-center justify-between rounded-md border border-border px-3 py-2.5 text-left text-[13.5px] hover:border-border-strong disabled:cursor-default disabled:border-accent/50 disabled:bg-accent-soft/40",
            )}
          >
            <span>{s.name}</span>
            <span className="text-[12px] text-ink-subtle">{s.kind === "open" ? `${s.probability}%` : t(`sales.kind.${s.kind}`)}</span>
          </button>
        ))}
      </div>
    </Dialog>
  );
}
