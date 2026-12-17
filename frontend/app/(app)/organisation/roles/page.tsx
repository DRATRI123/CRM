"use client";

import { useCallback } from "react";
import { KeyRound, Lock, Users } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { Role } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { roleLabel } from "@/lib/org";
import { useResource } from "@/lib/use-resource";

export default function RolesPage() {
  const { t } = useI18n();
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<Role[]>("/api/v1/roles"), [api]);
  const { data, loading, error } = useResource(active ? fetcher : null);

  const describe = (r: Role) =>
    r.template_key === "admin" || r.template_key === "manager" || r.template_key === "employee"
      ? t(`role.${r.template_key}.description`)
      : (r.description ?? "");

  return (
    <>
      <PageHeader title={t("nav.roles")} description={t("roles.subtitle")} />
      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : loading && !data ? (
        <Card>
          <SkeletonRows rows={3} />
        </Card>
      ) : !data?.length ? (
        <Card>
          <EmptyState icon={KeyRound} title={t("roles.empty")} />
        </Card>
      ) : (
        <div className="grid gap-4 md:grid-cols-3">
          {data.map((r) => (
            <Card key={r.id} className="flex flex-col p-5">
              <div className="flex items-center gap-2">
                <h2 className="text-[15px] font-semibold">{roleLabel(r, t)}</h2>
                {r.is_system && (
                  <Badge>
                    <Lock className="size-3" aria-hidden />
                    {t("roles.system")}
                  </Badge>
                )}
              </div>
              <p className="mt-1.5 flex-1 text-[13px] leading-5 text-ink-muted">{describe(r)}</p>
              <dl className="mt-5 grid grid-cols-2 gap-3 border-t border-border pt-4">
                <div>
                  <dt className="flex items-center gap-1 text-[11px] tracking-wide text-ink-subtle uppercase">
                    <Users className="size-3" aria-hidden />
                    {t("roles.members")}
                  </dt>
                  <dd className="mt-0.5 font-mono text-[18px] font-medium tabular-nums">{r.member_count}</dd>
                </div>
                <div>
                  <dt className="flex items-center gap-1 text-[11px] tracking-wide text-ink-subtle uppercase">
                    <KeyRound className="size-3" aria-hidden />
                    {t("roles.permissions")}
                  </dt>
                  <dd className="mt-0.5 font-mono text-[18px] font-medium tabular-nums">{r.permission_count}</dd>
                </div>
              </dl>
            </Card>
          ))}
        </div>
      )}
      <p className="mt-4 text-[12.5px] text-ink-subtle">{t("roles.ownerNote")}</p>
    </>
  );
}
