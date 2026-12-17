"use client";

import { useCallback, useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { Blocks, Plus, Settings2 } from "lucide-react";

import { ENTITY_META } from "@/components/custom/entity-fields";
import { ModuleIcon } from "@/components/custom/module-icon";
import { ModuleSheet } from "@/components/custom/module-sheet";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { ModuleList } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

export default function ModulesPage() {
  const { t, formatRelative } = useI18n();
  const router = useRouter();
  const { api, active, can } = useCompany();
  const allowed = can("custom.records.view") || can("custom.modules.manage");
  const [creating, setCreating] = useState(false);
  const fetcher = useCallback(() => api<ModuleList>("/api/v1/custom/modules"), [api]);
  const res = useResource(active && allowed ? fetcher : null);
  const d = res.data;

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.custom")}
        title={t("nav.modules")}
        description={t("custom.hub.subtitle")}
        actions={
          d?.can_manage && (
            <Button variant="primary" onClick={() => setCreating(true)}>
              <Plus className="size-4" aria-hidden />
              {t("custom.module.new")}
            </Button>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("custom.noAccess")}</Alert>
      ) : res.error ? (
        <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
      ) : !d ? (
        <Card>
          <SkeletonRows rows={3} />
        </Card>
      ) : d.data.length === 0 ? (
        <Card>
          <EmptyState
            icon={Blocks}
            title={t("custom.hub.empty")}
            description={d.can_manage ? t("custom.hub.emptyBuilder") : t("custom.hub.emptyUser")}
            action={
              d.can_manage && (
                <Button variant="primary" onClick={() => setCreating(true)}>
                  <Plus className="size-4" aria-hidden />
                  {t("custom.module.new")}
                </Button>
              )
            }
          />
        </Card>
      ) : (
        <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {d.data.map((m) => (
            <li key={m.id}>
              <Card className="relative flex h-full flex-col p-4 transition-colors hover:border-border-strong">
                <div className="flex items-start gap-3">
                  <ModuleIcon icon={m.icon} color={m.color} />
                  <div className="min-w-0 flex-1">
                    <Link href={`/modules/records?m=${m.key}`} className="block truncate text-[15px] font-semibold after:absolute after:inset-0">
                      {m.plural_name}
                    </Link>
                    <p className="line-clamp-2 text-[12.5px] text-ink-muted">{m.description ?? t("custom.hub.fields", { n: m.field_count })}</p>
                  </div>
                  {!m.is_active && <Badge tone="warning">{t("custom.module.off")}</Badge>}
                </div>
                <div className="mt-auto flex items-center gap-3 pt-4 text-[12px] text-ink-subtle">
                  <span className="font-mono tabular-nums">{t("custom.hub.records", { n: m.record_count })}</span>
                  <span>{t("custom.hub.updated", { when: formatRelative(new Date(m.updated_at)) })}</span>
                  {d.can_manage && (
                    <Link href={`/modules/build?m=${m.key}`} className="relative z-[1] ml-auto inline-flex items-center gap-1 rounded px-1.5 py-1 text-ink-muted hover:bg-surface-sunken hover:text-ink">
                      <Settings2 className="size-3.5" aria-hidden />
                      {t("custom.hub.build")}
                    </Link>
                  )}
                </div>
              </Card>
            </li>
          ))}
        </ul>
      )}
      {d?.can_manage && d.entities.length > 0 && (
        <section className="mt-8" aria-labelledby="builtin-title">
          <h2 id="builtin-title" className="text-[15px] font-semibold">
            {t("custom.entity.hubTitle")}
          </h2>
          <p className="mt-0.5 mb-3 text-[13px] text-ink-muted">{t("custom.entity.hubHint")}</p>
          <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
            {d.entities.map((e) => {
              const meta = ENTITY_META[e.entity];
              const Icon = meta.icon;
              return (
                <li key={e.entity}>
                  <Card className="relative flex items-center gap-3 p-4 transition-colors hover:border-border-strong">
                    <span className="grid size-9 shrink-0 place-items-center rounded-md bg-surface-sunken text-ink-muted">
                      <Icon className="size-[18px]" aria-hidden />
                    </span>
                    <div className="min-w-0">
                      <Link href={`/modules/build?m=${e.entity}`} className="block truncate text-[14px] font-semibold after:absolute after:inset-0">
                        {t(meta.label)}
                      </Link>
                      <p className="text-[12.5px] text-ink-muted">{e.field_count ? t("custom.entity.customCount", { n: e.field_count }) : t("custom.entity.noneYet")}</p>
                    </div>
                  </Card>
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <ModuleSheet open={creating} module={null} onClose={() => setCreating(false)} onSaved={(m) => router.push(`/modules/build?m=${m.key}`)} />
    </>
  );
}
