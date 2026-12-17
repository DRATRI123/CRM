"use client";

import { useCallback } from "react";
import Link from "next/link";
import { CalendarClock, ChevronRight, FileText, KanbanSquare, Package, Target, Trophy, type LucideIcon } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { buttonClass } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { SalesSummary } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { formatMoney } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { isPast } from "@/lib/sales";
import { useResource } from "@/lib/use-resource";

function Kpi({ label, value, sub, href, icon: Icon }: { label: string; value: string; sub?: string; href: string; icon: LucideIcon }) {
  return (
    <Link href={href} className="group rounded-lg border border-border bg-surface p-4 shadow-card transition-colors hover:border-border-strong">
      <div className="flex items-center justify-between text-[12px] font-medium tracking-wide text-ink-subtle uppercase">
        {label}
        <Icon className="size-4 text-ink-subtle transition-colors group-hover:text-accent" aria-hidden />
      </div>
      <div className="mt-3 truncate font-mono text-[24px] leading-none font-medium tracking-tight tabular-nums">{value}</div>
      {sub && <div className="mt-2 truncate text-[12.5px] text-ink-muted">{sub}</div>}
    </Link>
  );
}

export default function SalesOverviewPage() {
  const { t, locale, formatDate } = useI18n();
  const { api, active, can } = useCompany();
  const allowed = can("sales.opportunities.view") || can("sales.quotes.view") || can("sales.orders.view");
  const fetcher = useCallback(() => api<SalesSummary>("/api/v1/sales/summary"), [api]);
  const { data: s, error, loading } = useResource(active && allowed ? fetcher : null);
  const money = (v: string) => (s ? formatMoney(locale, v, s.currency) : "");
  const month = s ? new Intl.DateTimeFormat(locale, { month: "long" }).format(new Date(`${s.period_start}T00:00:00`)) : "";

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.sales")}
        title={t("nav.salesOverview")}
        description={t("sales.overview.subtitle")}
        actions={
          can("sales.opportunities.view") && (
            <Link href="/sales/pipeline" className={buttonClass("primary")}>
              <KanbanSquare className="size-4" aria-hidden />
              {t("sales.overview.openBoard")}
            </Link>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("sales.noAccess")}</Alert>
      ) : error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : loading && !s ? (
        <Card>
          <SkeletonRows rows={5} />
        </Card>
      ) : s ? (
        <>
          <div className="mb-6 grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
            {s.can_view_opportunities && (
              <Kpi
                label={t("sales.overview.openPipeline")}
                value={money(s.open_value)}
                sub={t("sales.overview.openSub", { n: String(s.open_count), weighted: money(s.weighted_value) })}
                href="/sales/pipeline"
                icon={KanbanSquare}
              />
            )}
            {s.can_view_opportunities && (
              <Kpi
                label={t("sales.overview.wonIn", { month })}
                value={money(s.won_value)}
                sub={t("sales.overview.wonSub", { won: String(s.won_count), lost: String(s.lost_count) })}
                href="/sales/pipeline"
                icon={Trophy}
              />
            )}
            {s.can_view_quotes && (
              <Kpi
                label={t("sales.overview.quotesAwaiting")}
                value={money(s.quotes_awaiting_value)}
                sub={t("sales.overview.quotesSub", { n: String(s.quotes_awaiting) })}
                href="/sales/quotes"
                icon={FileText}
              />
            )}
            {s.can_view_orders && (
              <Kpi
                label={t("sales.overview.ordersIn", { month })}
                value={money(s.orders_value)}
                sub={t("sales.overview.ordersSub", { n: String(s.orders_count) })}
                href="/sales/orders"
                icon={Package}
              />
            )}
          </div>
          <div className="grid gap-4 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
            {s.can_view_opportunities && (
              <Card>
                <div className="flex items-center justify-between border-b border-border px-5 py-3">
                  <h2 className="text-[14px] font-semibold">{t("sales.overview.closingSoon")}</h2>
                  <span className="text-[12px] text-ink-subtle">{t("sales.overview.closingSoonHint")}</span>
                </div>
                {!s.closing_soon.length ? (
                  <EmptyState icon={CalendarClock} title={t("sales.overview.nothingClosing")} />
                ) : (
                  <ul className="divide-y divide-border">
                    {s.closing_soon.map((o) => {
                      const late = isPast(o.expected_close_date);
                      return (
                        <li key={o.id}>
                          <Link href={`/sales/opportunity?id=${o.id}`} className="flex items-center gap-3 px-5 py-3 hover:bg-surface-sunken/60">
                            <div className="min-w-0 flex-1">
                              <p className="truncate text-[13.5px] font-medium">{o.title}</p>
                              <p className="truncate text-[12px] text-ink-subtle">{[o.customer_name, o.stage_name].filter(Boolean).join(" · ")}</p>
                            </div>
                            <div className="text-right">
                              <p className="font-mono text-[13px] tabular-nums">{formatMoney(locale, o.amount, o.currency)}</p>
                              {o.expected_close_date && (
                                <p className={cn("text-[12px]", late ? "font-medium text-danger" : "text-ink-subtle")}>
                                  {late && <Badge tone="danger">{t("sales.opp.overdue")}</Badge>} {formatDate(new Date(`${o.expected_close_date}T00:00:00`))}
                                </p>
                              )}
                            </div>
                            <ChevronRight className="size-4 text-ink-subtle" aria-hidden />
                          </Link>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </Card>
            )}
            <Card className="p-5">
              <h2 className="mb-3 text-[14px] font-semibold">{t("sales.overview.shortcuts")}</h2>
              <ul className="flex flex-col gap-1 text-[13.5px]">
                {can("sales.quotes.create") && (
                  <li>
                    <Link href="/sales/quote" className="flex items-center gap-2 rounded-md px-2 py-1.5 hover:bg-surface-sunken">
                      <FileText className="size-4 text-ink-subtle" aria-hidden />
                      {t("sales.quote.new")}
                    </Link>
                  </li>
                )}
                {can("sales.orders.create") && (
                  <li>
                    <Link href="/sales/order" className="flex items-center gap-2 rounded-md px-2 py-1.5 hover:bg-surface-sunken">
                      <Package className="size-4 text-ink-subtle" aria-hidden />
                      {t("sales.order.new")}
                    </Link>
                  </li>
                )}
                {can("sales.targets.view") && (
                  <li>
                    <Link href="/sales/targets" className="flex items-center gap-2 rounded-md px-2 py-1.5 hover:bg-surface-sunken">
                      <Target className="size-4 text-ink-subtle" aria-hidden />
                      {t("nav.targets")}
                    </Link>
                  </li>
                )}
              </ul>
            </Card>
          </div>
        </>
      ) : null}
    </>
  );
}
