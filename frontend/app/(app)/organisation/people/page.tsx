"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import Link from "next/link";
import { ChevronRight, Crown, MailPlus, Search, Users } from "lucide-react";

import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { Branch, Department, Member, Role } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { roleLabel } from "@/lib/org";
import { useResource } from "@/lib/use-resource";

import { MemberSheet } from "./member-sheet";

type Tab = "current" | "left";

export default function PeoplePage() {
  const { t } = useI18n();
  const { me } = useAuth();
  const { api, can, active } = useCompany();
  const [tab, setTab] = useState<Tab>("current");
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");
  const [selected, setSelected] = useState<string | null>(null);

  useEffect(() => {
    const h = setTimeout(() => setDebounced(query.trim()), 250);
    return () => clearTimeout(h);
  }, [query]);

  const fetchMembers = useCallback(() => {
    const qs = new URLSearchParams({ status: tab });
    if (debounced) qs.set("q", debounced);
    return api<Member[]>(`/api/v1/members?${qs}`);
  }, [api, tab, debounced]);
  const members = useResource(active ? fetchMembers : null);

  // Everything the edit sheet needs to offer choices; each list only if the caller may read it.
  const fetchLookups = useCallback(async () => {
    const opt = <T,>(perm: string, path: string) => (can(perm) ? api<T[]>(path) : Promise.resolve([] as T[]));
    const [all, branches, departments, roles] = await Promise.all([
      api<Member[]>("/api/v1/members?status=active"),
      opt<Branch>("company.branches.view", "/api/v1/branches"),
      opt<Department>("company.departments.view", "/api/v1/departments"),
      opt<Role>("company.roles.view", "/api/v1/roles"),
    ]);
    return { members: all, branches, departments, roles };
  }, [api, can]);
  const lookups = useResource(active ? fetchLookups : null);

  const list = useMemo(() => members.data ?? [], [members.data]);
  const selectedMember = useMemo(() => list.find((m) => m.id === selected) ?? null, [list, selected]);
  const interactive = can("company.members.edit") || can("company.members.assign") || can("company.members.delete");
  const roleNames = useMemo(() => new Map((lookups.data?.roles ?? []).map((r) => [r.id, roleLabel(r, t)])), [lookups.data, t]);

  return (
    <>
      <PageHeader
        title={t("nav.people")}
        description={t("people.subtitle")}
        actions={
          can("company.members.create") && (
            <Link href="/organisation/invitations">
              <Button variant="primary">
                <MailPlus className="size-4" aria-hidden />
                {t("people.invite")}
              </Button>
            </Link>
          )
        }
      />
      <div className="mb-4 flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div role="tablist" aria-label={t("people.filter")} className="inline-flex rounded-md border border-border bg-surface-sunken p-0.5">
          {(["current", "left"] as const).map((k) => (
            <button
              key={k}
              role="tab"
              aria-selected={tab === k}
              onClick={() => setTab(k)}
              className={cn(
                "h-8 rounded-[5px] px-3 text-[13px] transition-colors",
                tab === k ? "bg-surface-raised font-medium text-ink shadow-card" : "text-ink-muted hover:text-ink",
              )}
            >
              {t(`people.tab.${k}`)}
            </button>
          ))}
        </div>
        <div className="relative sm:w-72">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
          <Input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t("people.search")} aria-label={t("people.search")} className="pl-9" type="search" />
        </div>
      </div>

      {members.error ? (
        <Alert tone="danger">{toFormErrors(members.error).form}</Alert>
      ) : (
        <Card className="overflow-hidden">
          <div className="hidden grid-cols-[minmax(0,2fr)_minmax(0,1.4fr)_minmax(0,1.4fr)_24px] gap-4 border-b border-border bg-surface-sunken/50 px-5 py-2.5 text-[11.5px] font-medium tracking-wide text-ink-subtle uppercase md:grid">
            <span>{t("people.col.person")}</span>
            <span>{t("people.col.placement")}</span>
            <span>{t("people.col.roles")}</span>
            <span />
          </div>
          {members.loading && !members.data ? (
            <SkeletonRows rows={5} />
          ) : list.length === 0 ? (
            <EmptyState icon={Users} title={debounced ? t("people.noMatches") : t("people.empty")} description={debounced ? undefined : t("people.emptyHint")} />
          ) : (
            <ul className="divide-y divide-border">
              {list.map((m) => {
                const Row = interactive ? "button" : "div";
                return (
                  <li key={m.id}>
                    <Row
                      {...(interactive ? { type: "button" as const, onClick: () => setSelected(m.id) } : {})}
                      className={cn(
                        "grid w-full grid-cols-[1fr_auto] items-center gap-x-4 gap-y-1 px-4 py-3 text-left md:grid-cols-[minmax(0,2fr)_minmax(0,1.4fr)_minmax(0,1.4fr)_24px] md:px-5",
                        interactive && "hover:bg-surface-sunken/60 focus-visible:bg-surface-sunken/60 focus-visible:outline-none",
                      )}
                    >
                      <div className="flex min-w-0 items-center gap-3">
                        <MemberAvatar name={m.full_name} seed={m.user_id} dim={m.status !== "active"} />
                        <div className="min-w-0">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate text-[14px] font-medium">{m.display_name || m.full_name}</span>
                            {m.is_owner && <Crown className="size-3.5 shrink-0 text-saffron" aria-label={t("company.role.owner")} />}
                            {m.user_id === me?.user.id && <Badge tone="accent">{t("people.you")}</Badge>}
                            {m.status === "suspended" && <Badge tone="warning">{t("status.suspended")}</Badge>}
                          </div>
                          <div className="truncate text-[12.5px] text-ink-subtle">{m.email}</div>
                        </div>
                      </div>
                      <div className="col-start-1 min-w-0 pl-12 text-[13px] md:col-start-auto md:pl-0">
                        <div className="truncate text-ink">{m.job_title ?? <span className="text-ink-subtle">{t("people.noTitle")}</span>}</div>
                        <div className="truncate text-[12px] text-ink-subtle">
                          {[m.branch_name, m.department_name].filter(Boolean).join(" · ") || "—"}
                          {m.reports_to_name && ` · ${t("people.reportsTo", { name: m.reports_to_name })}`}
                        </div>
                      </div>
                      <div className="col-start-1 flex min-w-0 flex-wrap gap-1 pl-12 md:col-start-auto md:pl-0">
                        {m.is_owner ? (
                          <Badge tone="saffron">{t("company.role.owner")}</Badge>
                        ) : m.roles.length === 0 ? (
                          <span className="text-[12.5px] text-ink-subtle">{t("people.roles.none")}</span>
                        ) : (
                          m.roles.map((r) => (
                            <Badge key={`${r.role_id}:${r.branch_id ?? ""}:${r.department_id ?? ""}`} tone={r.branch_id || r.department_id ? "neutral" : "accent"}>
                              {roleNames.get(r.role_id) ?? r.role_name}
                              {(r.branch_id || r.department_id) && " ·"}
                              {r.branch_id && ` ${lookups.data?.branches.find((b) => b.id === r.branch_id)?.name ?? ""}`}
                              {r.department_id && ` ${lookups.data?.departments.find((d) => d.id === r.department_id)?.name ?? ""}`}
                            </Badge>
                          ))
                        )}
                      </div>
                      {interactive && <ChevronRight className="row-span-3 size-4 self-center text-ink-subtle md:row-span-1" aria-hidden />}
                    </Row>
                  </li>
                );
              })}
            </ul>
          )}
        </Card>
      )}
      <p className="mt-3 text-[12.5px] text-ink-subtle">{members.data && t("people.count", { count: list.length })}</p>

      <MemberSheet
        member={selectedMember}
        open={!!selectedMember}
        onClose={() => setSelected(null)}
        onChanged={(updated) => {
          if (updated) members.setData((prev) => prev?.map((m) => (m.id === updated.id ? updated : m)));
          void members.reload();
          void lookups.reload();
        }}
        lookups={lookups.data ?? { members: [], branches: [], departments: [], roles: [] }}
      />
    </>
  );
}
