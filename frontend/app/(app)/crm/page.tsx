"use client";

import { useCallback } from "react";
import Link from "next/link";
import { ArrowUpRight, BadgeCheck, Wallet, Magnet, Users } from "lucide-react";

import { ScoreRing } from "@/components/crm/score";
import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { PageHeader, SkeletonRows } from "@/components/ui/page";
import type { CrmSummary, Lead, Paged } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { LEAD_STATUSES, statusTone } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { formatMoney } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const BAR: Record<string, string> = {
  info: "bg-info",
  saffron: "bg-saffron",
  accent: "bg-accent",
  neutral: "bg-ink-subtle",
  danger: "bg-danger",
  success: "bg-success",
};

export default function CrmOverview() {
  const { t, locale, formatRelative } = useI18n();
  const { api, active, can } = useCompany();
  const fetcher = useCallback(() => api<CrmSummary>("/api/v1/crm/summary"), [api]);
  const summary = useResource(active ? fetcher : null);
  const hotFetcher = useCallback(() => api<Paged<Lead>>("/api/v1/leads?sort=score&per_page=5"), [api]);
  const hot = useResource(active && can("crm.leads.view") ? hotFetcher : null);
  const s = summary.data;
  const max = Math.max(1, ...(s?.leads_by_status.map((x) => x.count) ?? [1]));

  const kpis = s
    ? [
        { icon: Magnet, label: t("crm.kpi.openLeads"), value: String(s.open_leads), href: "/crm/leads", show: s.can_view_leads },
        { icon: Wallet, label: t("crm.kpi.pipeline"), value: formatMoney(locale, s.open_pipeline_value, s.currency), href: "/crm/leads", show: s.can_view_leads },
        { icon: BadgeCheck, label: t("crm.kpi.converted"), value: String(s.converted_last_30_days), href: "/crm/leads", show: s.can_view_leads },
        { icon: Users, label: t("crm.kpi.customers"), value: String(s.customers), sub: t("crm.kpi.newCustomers", { count: s.new_customers_last_30_days }), href: "/crm/customers", show: s.can_view_customers },
      ].filter((k) => k.show)
    : [];

  return (
    <>
      <PageHeader eyebrow={t("nav.section.crm")} title={t("nav.crmOverview")} description={t("crm.overview.subtitle")} />
      {summary.error ? (
        <Alert tone="danger">{toFormErrors(summary.error).form}</Alert>
      ) : !s ? (
        <Card>
          <SkeletonRows rows={3} />
        </Card>
      ) : !s.can_view_leads && !s.can_view_customers ? (
        <Alert tone="info">{t("crm.noAccess")}</Alert>
      ) : (
        <>
          <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
            {kpis.map((k) => (
              <Link key={k.label} href={k.href} className="group">
                <Card className="h-full p-5 transition-colors group-hover:border-border-strong">
                  <div className="flex items-center justify-between text-[12.5px] text-ink-muted">
                    <span className="flex items-center gap-1.5">
                      <k.icon className="size-4" aria-hidden />
                      {k.label}
                    </span>
                    <ArrowUpRight className="size-4 opacity-0 transition-opacity group-hover:opacity-100" aria-hidden />
                  </div>
                  <div className="mt-3 font-mono text-[26px] font-medium tracking-tight tabular-nums">{k.value}</div>
                  {k.sub && <div className="mt-1 text-[12px] text-ink-subtle">{k.sub}</div>}
                </Card>
              </Link>
            ))}
          </div>
          {s.can_view_leads && (
            <div className="mt-5 grid gap-5 lg:grid-cols-2">
              <Card className="p-5">
                <h2 className="text-[14px] font-semibold">{t("crm.overview.byStatus")}</h2>
                <ul className="mt-4 space-y-2.5">
                  {LEAD_STATUSES.map((st) => {
                    const n = s.leads_by_status.find((x) => x.status === st)?.count ?? 0;
                    return (
                      <li key={st} className="grid grid-cols-[110px_1fr_40px] items-center gap-3 text-[13px]">
                        <span className="text-ink-muted">{t(`crm.status.${st}`)}</span>
                        <span className="h-2 overflow-hidden rounded-full bg-surface-sunken">
                          <span className={`block h-full rounded-full ${BAR[statusTone[st]]}`} style={{ width: `${(n / max) * 100}%` }} />
                        </span>
                        <span className="text-right font-mono tabular-nums">{n}</span>
                      </li>
                    );
                  })}
                </ul>
              </Card>
              <Card className="overflow-hidden">
                <div className="flex items-center justify-between border-b border-border px-5 py-3">
                  <h2 className="text-[14px] font-semibold">{t("crm.overview.hot")}</h2>
                  <Link href="/crm/leads" className="text-[12.5px] text-accent hover:underline">
                    {t("crm.overview.allLeads")}
                  </Link>
                </div>
                {!hot.data ? (
                  <SkeletonRows rows={3} />
                ) : hot.data.data.length === 0 ? (
                  <p className="px-5 py-8 text-center text-[13px] text-ink-subtle">{t("crm.leads.empty")}</p>
                ) : (
                  <ul className="divide-y divide-border">
                    {hot.data.data.map((l) => (
                      <li key={l.id}>
                        <Link href={`/crm/lead?id=${l.id}`} className="flex items-center gap-3 px-5 py-2.5 hover:bg-surface-sunken/60">
                          <ScoreRing score={l.score} />
                          <span className="min-w-0 flex-1">
                            <span className="block truncate text-[13.5px] font-medium">{l.full_name}</span>
                            <span className="block truncate text-[12px] text-ink-subtle">
                              {[l.company_name, l.last_activity_at && formatRelative(new Date(l.last_activity_at))].filter(Boolean).join(" · ") || "—"}
                            </span>
                          </span>
                          <Badge tone={statusTone[l.status]}>{t(`crm.status.${l.status}`)}</Badge>
                        </Link>
                      </li>
                    ))}
                  </ul>
                )}
              </Card>
            </div>
          )}
        </>
      )}
    </>
  );
}
