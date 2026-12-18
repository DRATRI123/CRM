"use client";

import { Suspense, useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { Building, ChevronRight, Plus, Search, UserRound, Users } from "lucide-react";

import { CustomListControls, CustomRowValues, useCustomListState } from "@/components/custom/entity-fields";
import { CustomerSheet } from "@/components/crm/customer-sheet";
import { useMembers, useSources, useTagSuggestions } from "@/components/crm/hooks";
import { Pager } from "@/components/crm/pager";
import { ListTransferActions } from "@/components/integrations/list-actions";
import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Customer, Paged, Segment } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const PER_PAGE = 25;

function CustomersList() {
  const { t, formatRelative } = useI18n();
  const router = useRouter();
  const { api, active, can } = useCompany();
  const [q, setQ] = useState("");
  const [debounced, setDebounced] = useState("");
  const [kind, setKind] = useState("");
  const [status, setStatus] = useState("active");
  const [mine, setMine] = useState(false);
  const [tag, setTag] = useState("");
  const params = useSearchParams();
  const [segment, setSegment] = useState(params.get("segment") ?? "");
  const [sort, setSort] = useState("name");
  const [page, setPage] = useState(1);
  const [creating, setCreating] = useState(false);
  const [transferError, setTransferError] = useState<string>();

  useEffect(() => {
    const h = setTimeout(() => setDebounced(q.trim()), 250);
    return () => clearTimeout(h);
  }, [q]);
  const cl = useCustomListState("customer");
  useEffect(() => setPage(1), [debounced, kind, status, mine, tag, segment, sort, cl.param]);

  const allowed = can("crm.customers.view");
  const fetcher = useCallback(
    () =>
      api<Paged<Customer>>(
        `/api/v1/customers${query({ q: debounced, kind, status, owner: mine ? "me" : undefined, tag, segment_id: segment, sort, custom: cl.param, page, per_page: PER_PAGE })}`,
      ),
    [api, debounced, kind, status, mine, tag, segment, sort, cl.param, page],
  );
  const customers = useResource(active && allowed ? fetcher : null);
  const segFetcher = useCallback(() => api<Segment[]>("/api/v1/segments"), [api]);
  const segments = useResource(active && allowed ? segFetcher : null);
  const sources = useSources();
  const { members } = useMembers();
  const tags = useTagSuggestions();
  const filtered = !!(debounced || kind || tag || segment || mine || cl.param || status !== "active");

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.crm")}
        title={t("nav.customers")}
        description={t("crm.customers.subtitle")}
        actions={
          <div className="flex flex-wrap gap-2">
            {allowed && (
              <ListTransferActions entity="customer" filters={{ q: debounced, status: status || "all", tag }} onError={setTransferError} />
            )}
            {can("crm.customers.create") && (
              <Button variant="primary" onClick={() => setCreating(true)}>
                <Plus className="size-4" aria-hidden />
                {t("crm.customer.new")}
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
          {!!segments.data?.length && (
            <div className="mb-4 flex gap-2 overflow-x-auto pb-1" role="group" aria-label={t("crm.segments.title")}>
              <button
                type="button"
                aria-pressed={!segment}
                onClick={() => setSegment("")}
                className={cn(
                  "h-8 shrink-0 rounded-full border px-3 text-[12.5px] transition-colors",
                  !segment ? "border-accent bg-accent-soft font-medium text-accent" : "border-border text-ink-muted hover:text-ink",
                )}
              >
                {t("crm.segments.everyone")}
              </button>
              {segments.data.map((s) => (
                <button
                  key={s.id}
                  type="button"
                  aria-pressed={segment === s.id}
                  onClick={() => setSegment(segment === s.id ? "" : s.id)}
                  className={cn(
                    "flex h-8 shrink-0 items-center gap-1.5 rounded-full border px-3 text-[12.5px] transition-colors",
                    segment === s.id ? "border-accent bg-accent-soft font-medium text-accent" : "border-border text-ink-muted hover:text-ink",
                  )}
                >
                  <span className="size-2 rounded-full" style={{ background: s.color }} aria-hidden />
                  {s.name}
                  <span className="font-mono text-[11px] tabular-nums opacity-70">{s.customer_count}</span>
                </button>
              ))}
            </div>
          )}
          <div className="mb-4 flex flex-col gap-2 lg:flex-row lg:items-center">
            <div className="relative lg:w-72">
              <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
              <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("crm.customers.search")} aria-label={t("crm.customers.search")} className="pl-9" />
            </div>
            <div className="grid grid-cols-2 gap-2 sm:flex sm:flex-wrap lg:ml-auto">
              <Select aria-label={t("crm.field.kind")} value={kind} onChange={(e) => setKind(e.target.value)} className="h-8 text-[13px] sm:w-36">
                <option value="">{t("crm.filter.anyKind")}</option>
                <option value="business">{t("crm.kind.business")}</option>
                <option value="individual">{t("crm.kind.individual")}</option>
              </Select>
              <Select aria-label={t("crm.field.status")} value={status} onChange={(e) => setStatus(e.target.value)} className="h-8 text-[13px] sm:w-32">
                <option value="active">{t("crm.customer.active")}</option>
                <option value="inactive">{t("crm.customer.inactive")}</option>
                <option value="all">{t("crm.filter.all")}</option>
              </Select>
              <Select aria-label={t("crm.field.tags")} value={tag} onChange={(e) => setTag(e.target.value)} className="h-8 text-[13px] sm:w-36">
                <option value="">{t("crm.filter.anyTag")}</option>
                {tags.map((x) => (
                  <option key={x} value={x}>
                    {x}
                  </option>
                ))}
              </Select>
              <Select aria-label={t("crm.sort.label")} value={sort} onChange={(e) => setSort(e.target.value)} className="h-8 text-[13px] sm:w-40">
                {(["name", "recent", "activity"] as const).map((s) => (
                  <option key={s} value={s}>
                    {t(`crm.sort.${s}`)}
                  </option>
                ))}
              </Select>
              <label className="col-span-2 flex h-8 items-center gap-2 text-[13px] text-ink-muted">
                <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={mine} onChange={(e) => setMine(e.target.checked)} />
                {t("crm.filter.mine")}
              </label>
              <CustomListControls state={cl} members={members} />
            </div>
          </div>

          {customers.error ? (
            <Alert tone="danger">{toFormErrors(customers.error).form}</Alert>
          ) : (
            <Card className="overflow-hidden">
              <div className="hidden grid-cols-[minmax(0,2.2fr)_minmax(0,1.4fr)_minmax(0,1.2fr)_minmax(0,1fr)_20px] gap-4 border-b border-border bg-surface-sunken/50 px-5 py-2.5 text-[11.5px] font-medium tracking-wide text-ink-subtle uppercase md:grid">
                <span>{t("crm.col.customer")}</span>
                <span>{t("crm.col.contact")}</span>
                <span>{t("crm.col.owner")}</span>
                <span>{t("crm.col.lastActivity")}</span>
                <span />
              </div>
              {customers.loading && !customers.data ? (
                <SkeletonRows rows={6} />
              ) : !customers.data?.data.length ? (
                <EmptyState
                  icon={Users}
                  title={filtered ? t("crm.customers.noMatches") : t("crm.customers.empty")}
                  description={filtered ? undefined : t("crm.customers.emptyHint")}
                />
              ) : (
                <ul className="divide-y divide-border">
                  {customers.data.data.map((c) => {
                    const Icon = c.kind === "business" ? Building : UserRound;
                    return (
                      <li key={c.id}>
                        <Link
                          href={`/crm/customer?id=${c.id}`}
                          className="grid grid-cols-[1fr_auto] items-center gap-x-4 gap-y-1.5 px-4 py-3 hover:bg-surface-sunken/60 focus-visible:bg-surface-sunken/60 focus-visible:outline-none md:grid-cols-[minmax(0,2.2fr)_minmax(0,1.4fr)_minmax(0,1.2fr)_minmax(0,1fr)_20px] md:px-5"
                        >
                          <div className="flex min-w-0 items-center gap-3">
                            <span className={cn("grid size-9 shrink-0 place-items-center rounded-lg", c.status === "active" ? "bg-accent-soft text-accent" : "bg-surface-sunken text-ink-subtle")}>
                              <Icon className="size-4" aria-hidden />
                            </span>
                            <div className="min-w-0">
                              <div className="flex items-center gap-1.5">
                                <span className="truncate text-[14px] font-medium">{c.display_name}</span>
                                {c.status === "inactive" && <Badge>{t("crm.customer.inactive")}</Badge>}
                              </div>
                              <div className="truncate text-[12.5px] text-ink-subtle">{[c.city, c.industry, ...c.tags.slice(0, 2)].filter(Boolean).join(" · ") || t(`crm.kind.${c.kind}`)}</div>
                              <CustomRowValues columns={cl.columns} data={c.custom_data} members={members} className="mt-1" />
                            </div>
                          </div>
                          <div className="col-start-1 min-w-0 pl-12 text-[13px] md:col-start-auto md:pl-0">
                            <div className="truncate">{c.primary_contact ?? (c.kind === "individual" ? c.display_name : <span className="text-ink-subtle">—</span>)}</div>
                            <div className="truncate font-mono text-[12px] text-ink-subtle">{c.phone ?? c.email ?? ""}</div>
                          </div>
                          <div className="col-start-1 flex min-w-0 items-center gap-2 pl-12 text-[13px] md:col-start-auto md:pl-0">
                            {c.owner_name && <MemberAvatar name={c.owner_name} seed={c.owner_user_id ?? c.owner_name} size="sm" />}
                            <span className="truncate">{c.owner_name ?? "—"}</span>
                          </div>
                          <div className="col-start-2 row-start-1 text-right text-[12.5px] text-ink-subtle md:col-start-auto md:row-start-auto md:text-left">
                            {c.last_activity_at ? formatRelative(new Date(c.last_activity_at)) : t("crm.never")}
                          </div>
                          <ChevronRight className="hidden size-4 text-ink-subtle md:block" aria-hidden />
                        </Link>
                      </li>
                    );
                  })}
                </ul>
              )}
            </Card>
          )}
          {customers.data && <Pager page={page} perPage={PER_PAGE} total={customers.data.total} onPage={setPage} />}
        </>
      )}
      <CustomerSheet
        open={creating}
        customer={null}
        onClose={() => setCreating(false)}
        onSaved={(c) => router.push(`/crm/customer?id=${c.id}`)}
        sources={sources.data ?? []}
        members={members}
        tagSuggestions={tags}
      />
    </>
  );
}

export default function CustomersPage() {
  return (
    <Suspense>
      <CustomersList />
    </Suspense>
  );
}
