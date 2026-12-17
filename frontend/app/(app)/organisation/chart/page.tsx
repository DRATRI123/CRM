"use client";

import Link from "next/link";
import { useCallback, useMemo, useState } from "react";
import { ChevronDown, ChevronRight, Crown, Network, Search } from "lucide-react";

import { MemberAvatar } from "@/components/org/member-avatar";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { Member } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { orgChart, teamSize, type ChartNode } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

function PersonCard({ m, highlight, href }: { m: Member; highlight: boolean; href: string | null }) {
  const { t } = useI18n();
  const body = (
    <>
      <MemberAvatar name={m.full_name} seed={m.user_id} size="sm" />
      <span className="min-w-0">
        <span className="flex items-center gap-1 truncate text-[13px] font-medium">
          {m.full_name}
          {m.is_owner && <Crown className="size-3.5 shrink-0 text-saffron" aria-label={t("company.role.owner")} />}
        </span>
        <span className="block truncate text-[12px] text-ink-muted">
          {[m.job_title, m.department_name ?? m.branch_name].filter(Boolean).join(" · ") || t("people.noTitle")}
        </span>
      </span>
    </>
  );
  const cls = cn(
    "flex min-w-0 flex-1 items-center gap-2.5 rounded-lg border bg-surface-raised px-3 py-2 shadow-card transition-colors",
    highlight ? "border-accent ring-2 ring-accent/20" : "border-border",
    href && "hover:border-border-strong",
  );
  return href ? (
    <Link href={href} className={cls}>
      {body}
    </Link>
  ) : (
    <div className={cls}>{body}</div>
  );
}

function Branch({
  node,
  depth,
  collapsed,
  toggle,
  match,
  canOpen,
}: {
  node: ChartNode;
  depth: number;
  collapsed: Set<string>;
  toggle: (id: string) => void;
  match: (m: Member) => boolean;
  canOpen: boolean;
}) {
  const { t } = useI18n();
  const closed = collapsed.has(node.member.id);
  const size = teamSize(node);
  return (
    <li className="relative">
      <div className="flex items-center gap-1.5">
        {node.reports.length > 0 ? (
          <button
            type="button"
            onClick={() => toggle(node.member.id)}
            aria-expanded={!closed}
            aria-label={t(closed ? "chart.expand" : "chart.collapse", { name: node.member.full_name })}
            className="grid size-6 shrink-0 place-items-center rounded text-ink-subtle hover:bg-surface-sunken hover:text-ink"
          >
            {closed ? <ChevronRight className="size-4" /> : <ChevronDown className="size-4" />}
          </button>
        ) : (
          <span className="size-6 shrink-0" />
        )}
        <PersonCard m={node.member} highlight={match(node.member)} href={canOpen ? `/hr/employee?id=${node.member.id}` : null} />
        {size > 0 && (
          <span className="shrink-0 rounded-full bg-surface-sunken px-2 py-0.5 font-mono text-[11px] text-ink-muted tabular-nums" title={t("chart.teamSize", { count: size })}>
            {size}
          </span>
        )}
      </div>
      {!closed && node.reports.length > 0 && (
        <ul className="mt-2 ml-3 flex flex-col gap-2 border-l border-border pl-4 sm:ml-6 sm:pl-6">
          {node.reports.map((r) => (
            <Branch key={r.member.id} node={r} depth={depth + 1} collapsed={collapsed} toggle={toggle} match={match} canOpen={canOpen} />
          ))}
        </ul>
      )}
    </li>
  );
}

export default function OrgChartPage() {
  const { t } = useI18n();
  const { api, active, can } = useCompany();
  const fetcher = useCallback(() => api<Member[]>("/api/v1/members?status=active"), [api]);
  const { data, loading, error } = useResource(active ? fetcher : null);
  const tree = useMemo(() => orgChart(data ?? []), [data]);
  const [collapsed, setCollapsed] = useState<Set<string>>(new Set());
  const [q, setQ] = useState("");
  const needle = q.trim().toLowerCase();
  const match = useCallback(
    (m: Member) => !!needle && [m.full_name, m.job_title ?? "", m.email].some((s) => s.toLowerCase().includes(needle)),
    [needle],
  );
  const toggle = (id: string) =>
    setCollapsed((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });

  return (
    <>
      <PageHeader title={t("nav.chart")} description={t("chart.subtitle")} />
      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : loading && !data ? (
        <Card>
          <SkeletonRows rows={4} />
        </Card>
      ) : !tree.length ? (
        <Card>
          <EmptyState icon={Network} title={t("chart.empty")} />
        </Card>
      ) : (
        <Card className="p-4 sm:p-6">
          <div className="relative mb-5 max-w-xs">
            <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
            <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("chart.find")} aria-label={t("chart.find")} className="pl-9" />
          </div>
          <ul className="flex max-w-3xl flex-col gap-2">
            {tree.map((n) => (
              <Branch key={n.member.id} node={n} depth={0} collapsed={collapsed} toggle={toggle} match={match} canOpen={can("hr.employees.view")} />
            ))}
          </ul>
          <p className="mt-6 text-[12px] text-ink-subtle">{t("chart.hint")}</p>
        </Card>
      )}
    </>
  );
}
