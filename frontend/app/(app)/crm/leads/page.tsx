"use client";

import { useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { ChevronRight, Magnet, Plus, Search } from "lucide-react";

import { CustomListControls, CustomRowValues, useCustomListState } from "@/components/custom/entity-fields";
import { useMembers, useSources, useTagSuggestions } from "@/components/crm/hooks";
import { LeadSheet } from "@/components/crm/lead-sheet";
import { Pager } from "@/components/crm/pager";
import { ListTransferActions } from "@/components/integrations/list-actions";
import { ScoreRing } from "@/components/crm/score";
import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { Lead, Paged } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { LEAD_STATUSES, query, statusTone } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { formatMoney } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

type View = "open" | "mine" | "unassigned" | "all";
const PER_PAGE = 25;

export default function LeadsPage() {
  const { t, locale, formatRelative } = useI18n();
  const router = useRouter();
  const { api, active, can } = useCompany();
  const [view, setView] = useState<View>("open");
  const [status, setStatus] = useState("");
  const [source, setSource] = useState("");
  const [sort, setSort] = useState("recent");
  const [tag, setTag] = useState("");
  const [q, setQ] = useState("");
  const [debounced, setDebounced] = useState("");
  const [page, setPage] = useState(1);
  const [creating, setCreating] = useState(false);
  const [transferError, setTransferError] = useState<string>();
  const cl = useCustomListState("lead");

  useEffect(() => {
    const h = setTimeout(() => setDebounced(q.trim()), 250);
    return () => clearTimeout(h);
  }, [q]);
  useEffect(() => setPage(1), [view, status, source, sort, tag, debounced, cl.param]);

  const allowed = can("crm.leads.view");
  const fetcher = useCallback(
    () =>
      api<Paged<Lead>>(
        `/api/v1/leads${query({
          q: debounced,
          status: status || (view === "all" ? "all" : "open"),
          owner: view === "mine" ? "me" : view === "unassigned" ? "unassigned" : undefined,
          source_id: source,
          tag,
          sort,
          custom: cl.param,
          page,
          per_page: PER_PAGE,
        })}`,
      ),
    [api, debounced, status, view, source, tag, sort, cl.param, page],
  );
  const leads = useResource(active && allowed ? fetcher : null);
  const sources = useSources();
  const { members } = useMembers();
  const tags = useTagSuggestions();
  const filtered = !!(debounced || status || source || tag || cl.param);

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.crm")}
        title={t("nav.leads")}
        description={t("crm.leads.subtitle")}
        actions={
          <div className="flex flex-wrap gap-2">
            {allowed && (
              <ListTransferActions entity="lead" filters={{ q: debounced, status: status || (view === "all" ? "all" : "open"), tag }} onError={setTransferError} />
            )}
            {can("crm.leads.create") && (
              <Button variant="primary" onClick={() => setCreating(true)}>
                <Plus className="size-4" aria-hidden />
                {t("crm.lead.new")}
              </Button>
            )}
          </div>
        }
      />
      {transferError && (
        <div className="mb-4">
          <Alert tone="danger">{transferError}</Alert>
        </div>
      )}
      {!allowed ? (
        <Alert tone="info">{t("crm.noAccess")}</Alert>
      ) : (
        <>
          <div className="mb-4 flex flex-col gap-3 lg:flex-row lg:items-center lg:justify-between">
            <Tabs<View>
              value={view}
              onChange={setView}
              label={t("crm.leads.view")}
              items={[
                { key: "open", label: t("crm.leads.tab.open") },
                { key: "mine", label: t("crm.leads.tab.mine") },
                { key: "unassigned", label: t("crm.leads.tab.unassigned") },
                { key: "all", label: t("crm.leads.tab.all") },
              ]}
            />
            <div className="relative lg:w-72">
              <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
              <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("crm.leads.search")} aria-label={t("crm.leads.search")} className="pl-9" />
            </div>
          </div>
          <div className="mb-4 grid grid-cols-2 gap-2 sm:flex sm:flex-wrap">
            <Select aria-label={t("crm.field.status")} value={status} onChange={(e) => setStatus(e.target.value)} className="h-8 text-[13px] sm:w-40">
              <option value="">{t("crm.filter.anyStatus")}</option>
              {LEAD_STATUSES.map((s) => (
                <option key={s} value={s}>
                  {t(`crm.status.${s}`)}
                </option>
              ))}
            </Select>
            <Select aria-label={t("crm.field.source")} value={source} onChange={(e) => setSource(e.target.value)} className="h-8 text-[13px] sm:w-40">
              <option value="">{t("crm.filter.anySource")}</option>
              {(sources.data ?? []).map((s) => (
                <option key={s.id} value={s.id}>
                  {s.name}
                </option>
              ))}
            </Select>
            <Select aria-label={t("crm.field.tags")} value={tag} onChange={(e) => setTag(e.target.value)} className="h-8 text-[13px] sm:w-40">
              <option value="">{t("crm.filter.anyTag")}</option>
              {tags.map((x) => (
                <option key={x} value={x}>
                  {x}
                </option>
              ))}
            </Select>
            <Select aria-label={t("crm.sort.label")} value={sort} onChange={(e) => setSort(e.target.value)} className="h-8 text-[13px] sm:w-44">
              {(["recent", "score", "activity", "value", "name"] as const).map((s) => (
                <option key={s} value={s}>
                  {t(`crm.sort.${s}`)}
                </option>
              ))}
            </Select>
            <CustomListControls state={cl} members={members} />
          </div>

          {leads.error ? (
            <Alert tone="danger">{toFormErrors(leads.error).form}</Alert>
          ) : (
            <Card className="overflow-hidden">
              <div className="hidden grid-cols-[minmax(0,2.2fr)_minmax(0,1fr)_minmax(0,1.2fr)_minmax(0,1fr)_20px] gap-4 border-b border-border bg-surface-sunken/50 px-5 py-2.5 text-[11.5px] font-medium tracking-wide text-ink-subtle uppercase md:grid">
                <span>{t("crm.col.lead")}</span>
                <span>{t("crm.col.status")}</span>
                <span>{t("crm.col.owner")}</span>
                <span className="text-right">{t("crm.col.value")}</span>
                <span />
              </div>
              {leads.loading && !leads.data ? (
                <SkeletonRows rows={6} />
              ) : !leads.data?.data.length ? (
                <EmptyState
                  icon={Magnet}
                  title={filtered ? t("crm.leads.noMatches") : t("crm.leads.empty")}
                  description={filtered ? undefined : t("crm.leads.emptyHint")}
                  action={
                    !filtered &&
                    can("crm.leads.create") && (
                      <Button variant="primary" onClick={() => setCreating(true)}>
                        <Plus className="size-4" aria-hidden />
                        {t("crm.lead.new")}
                      </Button>
                    )
                  }
                />
              ) : (
                <ul className="divide-y divide-border">
                  {leads.data.data.map((l) => (
                    <li key={l.id}>
                      <Link
                        href={`/crm/lead?id=${l.id}`}
                        className="grid grid-cols-[1fr_auto] items-center gap-x-4 gap-y-1.5 px-4 py-3 hover:bg-surface-sunken/60 focus-visible:bg-surface-sunken/60 focus-visible:outline-none md:grid-cols-[minmax(0,2.2fr)_minmax(0,1fr)_minmax(0,1.2fr)_minmax(0,1fr)_20px] md:px-5"
                      >
                        <div className="flex min-w-0 items-center gap-3">
                          <ScoreRing score={l.score} />
                          <div className="min-w-0">
                            <div className="truncate text-[14px] font-medium">{l.full_name}</div>
                            <div className="truncate text-[12.5px] text-ink-subtle">
                              {[l.company_name, l.source_name, l.last_activity_at && t("crm.lastActivity", { when: formatRelative(new Date(l.last_activity_at)) })]
                                .filter(Boolean)
                                .join(" · ") || l.email || l.phone || "—"}
                            </div>
                            <CustomRowValues columns={cl.columns} data={l.custom_data} members={members} className="mt-1" />
                          </div>
                        </div>
                        <div className="col-start-1 flex flex-wrap items-center gap-1 pl-[42px] md:col-start-auto md:pl-0">
                          <Badge tone={statusTone[l.status]}>{t(`crm.status.${l.status}`)}</Badge>
                          {l.tags.slice(0, 2).map((x) => (
                            <Badge key={x}>{x}</Badge>
                          ))}
                        </div>
                        <div className="col-start-1 flex min-w-0 items-center gap-2 pl-[42px] text-[13px] md:col-start-auto md:pl-0">
                          {l.owner_name ? (
                            <>
                              <MemberAvatar name={l.owner_name} seed={l.owner_user_id ?? l.owner_name} size="sm" />
                              <span className="truncate">{l.owner_name}</span>
                            </>
                          ) : (
                            <span className="text-ink-subtle">{t("crm.owner.unassigned")}</span>
                          )}
                        </div>
                        <div className="col-start-2 row-start-1 text-right font-mono text-[13px] tabular-nums md:col-start-auto md:row-start-auto">
                          {l.estimated_value && l.currency ? formatMoney(locale, l.estimated_value, l.currency) : <span className="text-ink-subtle">—</span>}
                        </div>
                        <ChevronRight className="hidden size-4 text-ink-subtle md:block" aria-hidden />
                      </Link>
                    </li>
                  ))}
                </ul>
              )}
            </Card>
          )}
          {leads.data && <Pager page={page} perPage={PER_PAGE} total={leads.data.total} onPage={setPage} />}
        </>
      )}
      <LeadSheet
        open={creating}
        lead={null}
        onClose={() => setCreating(false)}
        onSaved={(l) => router.push(`/crm/lead?id=${l.id}`)}
        sources={sources.data ?? []}
        members={members}
        tagSuggestions={tags}
      />
    </>
  );
}
