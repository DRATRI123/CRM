"use client";

import { useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { ChevronRight, FileText, Plus, Search } from "lucide-react";

import { Pager } from "@/components/crm/pager";
import { Badge } from "@/components/ui/badge";
import { buttonClass } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Paged, Quotation } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { formatMoney } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { quoteState, quoteTone } from "@/lib/sales";
import { useResource } from "@/lib/use-resource";

const PER_PAGE = 25;
const STATUSES = ["open", "draft", "sent", "accepted", "declined", "expired", "all"] as const;

export default function QuotesPage() {
  const { t, locale, formatDate } = useI18n();
  const { api, active, can } = useCompany();
  const [q, setQ] = useState("");
  const [debounced, setDebounced] = useState("");
  const [status, setStatus] = useState<(typeof STATUSES)[number]>("open");
  const [mine, setMine] = useState(false);
  const [page, setPage] = useState(1);

  useEffect(() => {
    const h = setTimeout(() => setDebounced(q.trim()), 250);
    return () => clearTimeout(h);
  }, [q]);
  useEffect(() => setPage(1), [debounced, status, mine]);

  const allowed = can("sales.quotes.view");
  const fetcher = useCallback(
    () => api<Paged<Quotation>>(`/api/v1/quotations${query({ q: debounced, status, owner: mine ? "me" : undefined, page, per_page: PER_PAGE })}`),
    [api, debounced, status, mine, page],
  );
  const quotes = useResource(active && allowed ? fetcher : null);
  const filtered = !!(debounced || mine || status !== "open");
  const day = (iso: string) => formatDate(new Date(`${iso}T00:00:00`));

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.sales")}
        title={t("nav.quotes")}
        description={t("sales.quotes.subtitle")}
        actions={
          can("sales.quotes.create") && (
            <Link href="/sales/quote" className={buttonClass("primary")}>
              <Plus className="size-4" aria-hidden />
              {t("sales.quote.new")}
            </Link>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("sales.noAccess")}</Alert>
      ) : (
        <>
          <div className="mb-4 flex flex-col gap-2 sm:flex-row sm:items-center">
            <div className="relative sm:w-72">
              <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
              <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("sales.quotes.search")} aria-label={t("sales.quotes.search")} className="pl-9" />
            </div>
            <div className="flex items-center gap-3 sm:ml-auto">
              <Select aria-label={t("crm.field.status")} value={status} onChange={(e) => setStatus(e.target.value as (typeof STATUSES)[number])} className="h-8 w-40 text-[13px]">
                {STATUSES.map((s) => (
                  <option key={s} value={s}>
                    {t(`sales.quotes.filter.${s}`)}
                  </option>
                ))}
              </Select>
              <label className="flex h-8 items-center gap-2 text-[13px] text-ink-muted">
                <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={mine} onChange={(e) => setMine(e.target.checked)} />
                {t("crm.filter.mine")}
              </label>
            </div>
          </div>
          {quotes.error ? (
            <Alert tone="danger">{toFormErrors(quotes.error).form}</Alert>
          ) : (
            <Card className="overflow-hidden">
              <div className="hidden grid-cols-[minmax(0,1.1fr)_minmax(0,2fr)_minmax(0,1fr)_minmax(0,1fr)_20px] gap-4 border-b border-border bg-surface-sunken/50 px-5 py-2.5 text-[11.5px] font-medium tracking-wide text-ink-subtle uppercase md:grid">
                <span>{t("sales.col.number")}</span>
                <span>{t("sales.field.customer")}</span>
                <span>{t("sales.field.validUntil")}</span>
                <span className="text-right">{t("sales.total.total")}</span>
                <span />
              </div>
              {quotes.loading && !quotes.data ? (
                <SkeletonRows rows={6} />
              ) : !quotes.data?.data.length ? (
                <EmptyState icon={FileText} title={filtered ? t("sales.quotes.noMatches") : t("sales.quotes.empty")} description={filtered ? undefined : t("sales.quotes.emptyHint")} />
              ) : (
                <ul className="divide-y divide-border">
                  {quotes.data.data.map((x) => {
                    const s = quoteState(x);
                    return (
                      <li key={x.id}>
                        <Link
                          href={`/sales/quote?id=${x.id}`}
                          className="grid grid-cols-[1fr_auto] items-center gap-x-4 gap-y-1 px-4 py-3 hover:bg-surface-sunken/60 focus-visible:bg-surface-sunken/60 focus-visible:outline-none md:grid-cols-[minmax(0,1.1fr)_minmax(0,2fr)_minmax(0,1fr)_minmax(0,1fr)_20px] md:px-5"
                        >
                          <div className="flex min-w-0 items-center gap-2">
                            <span className="font-mono text-[13px] font-medium">{x.number}</span>
                            <Badge tone={quoteTone[s]}>{t(`sales.quote.status.${s}`)}</Badge>
                          </div>
                          <div className="col-start-1 min-w-0 text-[13px] md:col-start-auto">
                            <div className="truncate font-medium">{x.customer_name}</div>
                            {x.opportunity_title && <div className="truncate text-[12px] text-ink-subtle">{x.opportunity_title}</div>}
                          </div>
                          <div className="col-start-1 text-[12.5px] text-ink-muted md:col-start-auto">{day(x.valid_until)}</div>
                          <div className="col-start-2 row-start-1 text-right font-mono text-[13.5px] tabular-nums md:col-start-auto md:row-start-auto">
                            {formatMoney(locale, x.total, x.currency)}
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
          {quotes.data && quotes.data.total > PER_PAGE && (
            <div className="mt-4">
              <Pager page={page} perPage={PER_PAGE} total={quotes.data.total} onPage={setPage} />
            </div>
          )}
        </>
      )}
    </>
  );
}
