"use client";

import { useCallback, useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { BriefcaseBusiness, Home, LayoutGrid, PieChart, Plus, Square, UserRound, Users } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { DashboardDetail, DashboardList } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { relativeTime, useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const TEMPLATE_META: Record<string, { name: MessageKey; hint: MessageKey; icon: typeof Users }> = {
  business: { name: "an.tpl.business", hint: "an.tpl.businessHint", icon: BriefcaseBusiness },
  sales_team: { name: "an.tpl.sales_team", hint: "an.tpl.sales_teamHint", icon: Users },
  my_work: { name: "an.tpl.my_work", hint: "an.tpl.my_workHint", icon: UserRound },
};

export default function DashboardsPage() {
  const { t, locale } = useI18n();
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<DashboardList>("/api/v1/dashboards"), [api]);
  const res = useResource(active ? fetcher : null);
  const [creating, setCreating] = useState(false);
  const d = res.data;

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.workspace")}
        title={t("nav.dashboards")}
        description={t("an.subtitle")}
        actions={
          <Button variant="primary" onClick={() => setCreating(true)} disabled={!d}>
            <Plus className="size-4" />
            {t("an.newDashboard")}
          </Button>
        }
      />
      {res.error ? (
        <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
      ) : !d ? (
        <Card>
          <SkeletonRows rows={3} />
        </Card>
      ) : d.data.length === 0 ? (
        <Card>
          <EmptyState
            icon={PieChart}
            title={t("an.empty")}
            description={t("an.emptyHint")}
            action={
              <Button variant="primary" onClick={() => setCreating(true)}>
                <Plus className="size-4" />
                {t("an.newDashboard")}
              </Button>
            }
          />
        </Card>
      ) : (
        <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {d.data.map((b) => (
            <li key={b.id}>
              <Link
                href={`/dashboards/view?id=${b.id}`}
                className="group flex h-full flex-col gap-3 rounded-xl border border-border bg-surface p-4 shadow-card transition-colors hover:border-border-strong"
              >
                <div className="flex items-start justify-between gap-3">
                  <div className="flex min-w-0 items-center gap-2.5">
                    <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-accent-soft text-accent">
                      <LayoutGrid className="size-4.5" aria-hidden />
                    </span>
                    <div className="min-w-0">
                      <div className="truncate text-[14.5px] font-semibold group-hover:text-accent">{b.name}</div>
                      <div className="truncate text-[12px] text-ink-subtle">{b.owner_name ?? "—"}</div>
                    </div>
                  </div>
                  <div className="flex shrink-0 gap-1">
                    {b.is_home && (
                      <Badge tone="success">
                        <Home className="size-3" aria-hidden />
                        {t("an.home")}
                      </Badge>
                    )}
                    {b.is_shared && <Badge tone="info">{t("an.shared")}</Badge>}
                  </div>
                </div>
                {b.description && <p className="line-clamp-2 text-[12.5px] text-ink-muted">{b.description}</p>}
                <div className="mt-auto flex items-center justify-between text-[12px] text-ink-subtle">
                  <span>{t("an.widgetsN", { n: b.widget_count })}</span>
                  <span>{relativeTime(locale, new Date(b.updated_at))}</span>
                </div>
              </Link>
            </li>
          ))}
        </ul>
      )}
      {creating && d && <CreateDialog list={d} onClose={() => setCreating(false)} />}
    </>
  );
}

function CreateDialog({ list, onClose }: { list: DashboardList; onClose: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const router = useRouter();
  const [start, setStart] = useState<string>(list.templates[0]?.key ?? "blank");
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const copyOf = start.startsWith("copy:") ? start.slice(5) : null;

  const create = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const body: Record<string, string> = {};
      if (name.trim()) body.name = name.trim();
      if (copyOf) body.copy_from = copyOf;
      else if (start !== "blank") body.template = start;
      else if (!body.name) body.name = t("an.untitledDashboard");
      const d = await api<DashboardDetail>("/api/v1/dashboards", { method: "POST", body });
      router.push(`/dashboards/view?id=${d.id}`);
    } catch (e) {
      const f = toFormErrors(e);
      setError(f.form ?? Object.values(f.fields)[0]);
      setBusy(false);
    }
  };

  const Option = ({ value, icon: Icon, title, hint }: { value: string; icon: typeof Users; title: string; hint: string }) => (
    <label
      className={cn(
        "flex cursor-pointer items-start gap-3 rounded-lg border p-3 transition-colors",
        start === value ? "border-accent bg-accent-soft/60" : "border-border hover:border-border-strong",
      )}
    >
      <input type="radio" name="start" className="sr-only" checked={start === value} onChange={() => setStart(value)} />
      <span className="grid size-8 shrink-0 place-items-center rounded-md bg-surface-sunken text-ink-muted">
        <Icon className="size-4" aria-hidden />
      </span>
      <span className="min-w-0">
        <span className="block text-[13.5px] font-medium">{title}</span>
        <span className="block text-[12px] text-ink-muted">{hint}</span>
      </span>
    </label>
  );

  return (
    <Dialog
      open
      side
      onClose={onClose}
      title={t("an.newDashboard")}
      description={t("an.newHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={create} disabled={busy}>
            {t("an.create")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-5">
        {error && <Alert tone="danger">{error}</Alert>}
        <Field label={t("an.f.name")} htmlFor="db-name" hint={t("an.nameHint")}>
          <Input id="db-name" value={name} maxLength={120} onChange={(e) => setName(e.target.value)} />
        </Field>
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1.5 text-[13px] font-medium">{t("an.startFrom")}</legend>
          {list.templates.map((tpl) => {
            const meta = TEMPLATE_META[tpl.key];
            return meta ? <Option key={tpl.key} value={tpl.key} icon={meta.icon} title={t(meta.name)} hint={`${t(meta.hint)} · ${t("an.widgetsN", { n: tpl.widgets })}`} /> : null;
          })}
          <Option value="blank" icon={Square} title={t("an.blank")} hint={t("an.blankHint")} />
          {list.data.map((b) => (
            <Option key={b.id} value={`copy:${b.id}`} icon={LayoutGrid} title={t("an.copyOf", { name: b.name })} hint={t("an.widgetsN", { n: b.widget_count })} />
          ))}
        </fieldset>
      </div>
    </Dialog>
  );
}
