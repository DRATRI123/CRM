"use client";

import { useCallback } from "react";
import Link from "next/link";
import { ArrowRight, ArrowUpRight, Building2, Check, History, KeyRound, Mail, MailPlus, Network, Sparkles, Users } from "lucide-react";

import { ActivityItem } from "@/components/org/activity-item";
import { CompanyMark } from "@/components/shell/company-switcher";
import { Button } from "@/components/ui/button";
import { Card, CardHeader, CardTitle } from "@/components/ui/card";
import { EmptyState, SkeletonRows } from "@/components/ui/page";
import type { AuditEntry, Branch, CompanyProfile, Department, Invitation, Member, OwnedCompany } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

function greetingKey(hour: number): MessageKey {
  if (hour < 12) return "overview.greeting.morning";
  if (hour < 17) return "overview.greeting.afternoon";
  return "overview.greeting.evening";
}

function Stat({ label, value, href, icon: Icon }: { label: string; value: number | undefined; href: string; icon: typeof Users }) {
  return (
    <Link href={href} className="group rounded-lg border border-border bg-surface p-4 shadow-card transition-colors hover:border-border-strong">
      <div className="flex items-center justify-between text-[12px] font-medium tracking-wide text-ink-subtle uppercase">
        {label}
        <Icon className="size-4 text-ink-subtle transition-colors group-hover:text-accent" aria-hidden />
      </div>
      <div className="mt-3 font-mono text-[30px] leading-none font-medium tracking-tight tabular-nums">
        {value === undefined ? <span className="inline-block h-7 w-10 animate-pulse rounded bg-surface-sunken" /> : value}
      </div>
    </Link>
  );
}

type ServerStatus = { email: { configured: boolean }; google: { configured: boolean }; ai: { configured: boolean } };

/** For the server administrator until email, Google sign-in and AI are all connected. */
function ConnectServices({ status }: { status: ServerStatus }) {
  const { t } = useI18n();
  const items = [
    { key: "email", icon: Mail, done: status.email.configured },
    { key: "google", icon: KeyRound, done: status.google.configured },
    { key: "ai", icon: Sparkles, done: status.ai.configured },
  ] as const;
  if (items.every((i) => i.done)) return null;
  return (
    <Card className="p-5">
      <h2 className="text-[15px] font-semibold">{t("overview.connect.title")}</h2>
      <p className="mt-1 text-[13px] text-ink-muted">{t("overview.connect.hint")}</p>
      <ul className="mt-4 grid gap-2 md:grid-cols-3">
        {items.map(({ key, icon: Icon, done }) => (
          <li key={key}>
            <Link
              href={`/setup?tab=${key}`}
              className="flex h-full items-start gap-3 rounded-md border border-border p-3 transition-colors hover:border-border-strong hover:bg-surface-sunken"
            >
              <Icon className="mt-0.5 size-4 shrink-0 text-ink-muted" aria-hidden />
              <span className="flex-1">
                <span className="block text-[13.5px] font-medium">{t(`setup.tab.${key}`)}</span>
                <span className={cn("block text-[12.5px]", done ? "text-success" : "text-ink-subtle")}>
                  {t(done ? "int.setup.on" : `overview.connect.${key}`)}
                </span>
              </span>
              {done ? <Check className="size-4 text-success" aria-hidden /> : <ArrowRight className="mt-0.5 size-3.5 text-ink-subtle" aria-hidden />}
            </Link>
          </li>
        ))}
      </ul>
    </Card>
  );
}

export default function OverviewPage() {
  const { t } = useI18n();
  const { me, request } = useAuth();
  const { api, can, active, access, switchTo } = useCompany();

  const fetchOrg = useCallback(async () => {
    const opt = <T,>(perm: string, path: string) => (can(perm) ? api<T>(path) : Promise.resolve(undefined));
    const [members, branches, departments, invitations, activity, profile] = await Promise.all([
      opt<Member[]>("company.members.view", "/api/v1/members?status=active"),
      opt<Branch[]>("company.branches.view", "/api/v1/branches"),
      opt<Department[]>("company.departments.view", "/api/v1/departments"),
      opt<Invitation[]>("company.members.create", "/api/v1/invitations"),
      opt<AuditEntry[]>("audit.logs.view", "/api/v1/audit-logs?limit=8"),
      opt<CompanyProfile>("company.profile.view", "/api/v1/company"),
    ]);
    return { members, branches, departments, invitations, activity, profile };
  }, [api, can]);
  const org = useResource(active && access ? fetchOrg : null);

  const fetchPortfolio = useCallback(() => request<OwnedCompany[]>("/api/v1/owner/overview"), [request]);
  const ownsAny = me?.companies.some((c) => c.is_owner) ?? false;
  const portfolio = useResource(ownsAny ? fetchPortfolio : null);

  const fetchServer = useCallback(() => request<ServerStatus>("/api/v1/server/settings"), [request]);
  const server = useResource(me?.user.is_platform_admin ? fetchServer : null);

  const d = org.data;
  const pending = d?.invitations?.filter((i) => i.status === "pending").length;
  const name = (me?.user.display_name || me?.user.full_name || "").split(" ")[0] ?? "";

  const checklist = [
    { done: !!(d?.profile?.tax_id || d?.profile?.address?.city), label: t("overview.setup.profile"), href: "/organisation/settings", show: can("company.profile.edit") },
    { done: (d?.branches?.length ?? 0) > 1, label: t("overview.setup.branch"), href: "/organisation/branches", show: can("company.branches.create") },
    { done: (d?.departments?.length ?? 0) > 0, label: t("overview.setup.departments"), href: "/organisation/departments", show: can("company.departments.create") },
    { done: (d?.members?.length ?? 0) > 1 || (pending ?? 0) > 0, label: t("overview.setup.invite"), href: "/organisation/invitations", show: can("company.members.create") },
  ].filter((c) => c.show);
  const showChecklist = !!d && checklist.length > 0 && checklist.some((c) => !c.done);

  return (
    <div className="flex flex-col gap-8">
      <header className="flex flex-col gap-1">
        <div className="flex items-center gap-2 text-[13px] text-ink-muted">
          {active && <CompanyMark name={active.company_name} color={active.brand_color} size="sm" />}
          {active?.company_name}
        </div>
        <h1 className="text-[28px] font-semibold tracking-[-0.02em]">{t(greetingKey(new Date().getHours()), { name })}</h1>
        <p className="text-sm text-ink-muted">{t("overview.subtitle")}</p>
      </header>

      {server.data && <ConnectServices status={server.data} />}

      <section className="grid grid-cols-2 gap-3 lg:grid-cols-4" aria-label={t("overview.atAGlance")}>
        {can("company.members.view") && <Stat label={t("nav.people")} value={d?.members?.length} href="/organisation/people" icon={Users} />}
        {can("company.branches.view") && <Stat label={t("nav.branches")} value={d?.branches?.length} href="/organisation/branches" icon={Building2} />}
        {can("company.departments.view") && <Stat label={t("nav.departments")} value={d?.departments?.length} href="/organisation/departments" icon={Network} />}
        {can("company.members.create") && <Stat label={t("overview.pendingInvites")} value={pending} href="/organisation/invitations" icon={MailPlus} />}
      </section>

      <div className={cn("grid gap-6", showChecklist && "lg:grid-cols-[1fr_360px]")}>
        {can("audit.logs.view") ? (
          <Card className="overflow-hidden">
            <CardHeader className="border-b border-border pb-4">
              <CardTitle>{t("overview.recentActivity")}</CardTitle>
              <Link href="/organisation/activity" className="flex items-center gap-1 text-[13px] text-accent hover:underline">
                {t("overview.viewAll")}
                <ArrowRight className="size-3.5" aria-hidden />
              </Link>
            </CardHeader>
            {org.loading && !d ? (
              <SkeletonRows rows={4} />
            ) : d?.activity?.length ? (
              <ul className="divide-y divide-border">
                {d.activity.map((e) => (
                  <ActivityItem key={e.id} e={e} />
                ))}
              </ul>
            ) : (
              <EmptyState icon={History} title={t("activity.empty")} />
            )}
          </Card>
        ) : (
          !showChecklist && (
            <Card className="p-6 text-[13.5px] text-ink-muted">{t("overview.memberNote")}</Card>
          )
        )}

        {showChecklist && (
          <Card className="h-fit p-5">
            <h2 className="text-[15px] font-semibold">{t("overview.setup.title")}</h2>
            <p className="mt-1 text-[13px] text-ink-muted">
              {t("overview.setup.progress", { done: checklist.filter((c) => c.done).length, total: checklist.length })}
            </p>
            <div className="mt-3 h-1.5 overflow-hidden rounded-full bg-surface-sunken">
              <div className="h-full rounded-full bg-accent transition-[width]" style={{ width: `${(checklist.filter((c) => c.done).length / checklist.length) * 100}%` }} />
            </div>
            <ul className="mt-4 flex flex-col gap-1">
              {checklist.map((c) => (
                <li key={c.href}>
                  <Link href={c.href} className="flex items-center gap-3 rounded-md px-2 py-2 text-[13.5px] hover:bg-surface-sunken">
                    <span className={cn("grid size-5 shrink-0 place-items-center rounded-full border", c.done ? "border-accent bg-accent text-accent-ink" : "border-border-strong")}>
                      {c.done && <Check className="size-3" aria-hidden />}
                    </span>
                    <span className={cn("flex-1", c.done && "text-ink-subtle line-through")}>{c.label}</span>
                    {!c.done && <ArrowRight className="size-3.5 text-ink-subtle" aria-hidden />}
                  </Link>
                </li>
              ))}
            </ul>
          </Card>
        )}
      </div>

      {(portfolio.data?.length ?? 0) > 1 && (
        <section>
          <div className="mb-3 flex items-end justify-between">
            <div>
              <h2 className="text-[17px] font-semibold tracking-[-0.01em]">{t("overview.portfolio")}</h2>
              <p className="text-[13px] text-ink-muted">{t("overview.portfolioHint")}</p>
            </div>
            <Link href="/onboarding">
              <Button size="sm">{t("company.create")}</Button>
            </Link>
          </div>
          <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
            {portfolio.data!.map((c) => {
              const current = c.company_id === active?.company_id;
              return (
                <Card key={c.company_id} className={cn("p-4", current && "border-accent/50 ring-1 ring-accent/20")}>
                  <div className="flex items-center gap-3">
                    <CompanyMark name={c.name} color={c.brand_color} size="lg" />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-[14px] font-semibold">{c.name}</div>
                      <div className="truncate font-mono text-[11.5px] text-ink-subtle">{c.slug}</div>
                    </div>
                    {!current && (
                      <Button size="icon" variant="ghost" onClick={() => switchTo(c.company_id)} aria-label={t("palette.switchTo", { name: c.name })}>
                        <ArrowUpRight className="size-4" />
                      </Button>
                    )}
                  </div>
                  <dl className="mt-4 grid grid-cols-4 gap-2 border-t border-border pt-3 text-center">
                    {([["people", c.members], ["branches", c.branches], ["departments", c.departments], ["invites", c.pending_invitations]] as const).map(([k, v]) => (
                      <div key={k}>
                        <dd className="font-mono text-[16px] font-medium tabular-nums">{v}</dd>
                        <dt className="text-[10.5px] tracking-wide text-ink-subtle uppercase">{t(`overview.portfolio.${k}`)}</dt>
                      </div>
                    ))}
                  </dl>
                </Card>
              );
            })}
          </div>
        </section>
      )}
    </div>
  );
}
