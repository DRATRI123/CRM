"use client";

import { useCallback, useState } from "react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { Plus, Workflow as WorkflowIcon, Zap } from "lucide-react";

import { StateBadge, triggerText } from "@/components/automation/meta";
import { ENTITY_META } from "@/components/custom/entity-fields";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { EntityKey, WorkflowCatalog, WorkflowDetail, WorkflowList } from "@/lib/api";
import { RECIPES } from "@/lib/automation";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

export default function AutomationPage() {
  const { t, formatRelative } = useI18n();
  const { api, active, can } = useCompany();
  const allowed = can("automation.workflows.view");
  const fetcher = useCallback(() => api<WorkflowList>("/api/v1/workflows"), [api]);
  const res = useResource(active && allowed ? fetcher : null);
  const [creating, setCreating] = useState(false);
  const d = res.data;

  const newButton = d?.can_manage && (
    <Button variant="primary" onClick={() => setCreating(true)}>
      <Plus className="size-4" aria-hidden />
      {t("auto.new")}
    </Button>
  );

  return (
    <>
      <PageHeader eyebrow={t("nav.section.custom")} title={t("nav.automation")} description={t("auto.subtitle")} actions={newButton} />
      {!allowed ? (
        <Alert tone="info">{t("auto.noAccess")}</Alert>
      ) : res.error ? (
        <Alert tone="danger">{toFormErrors(res.error).form}</Alert>
      ) : !d ? (
        <Card>
          <SkeletonRows rows={3} />
        </Card>
      ) : d.data.length === 0 ? (
        <Card>
          <EmptyState icon={WorkflowIcon} title={t("auto.empty")} description={d.can_manage ? t("auto.emptyBuilder") : t("auto.emptyViewer")} action={newButton} />
        </Card>
      ) : (
        <Card className="overflow-hidden">
          <ul className="divide-y divide-border">
            {d.data.map((w) => {
              const meta = ENTITY_META[w.definition.trigger.entity];
              const Icon = meta.icon;
              return (
                <li key={w.id} className="relative flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-3.5 hover:bg-surface-sunken/60">
                  <span className={cn("grid size-9 shrink-0 place-items-center rounded-md", w.is_active ? "bg-accent-soft text-accent" : "bg-surface-sunken text-ink-subtle")}>
                    <Icon className="size-[18px]" aria-hidden />
                  </span>
                  <div className="min-w-0 flex-1 basis-56">
                    <Link href={`/automation/workflow?id=${w.id}`} className="block truncate text-[14.5px] font-semibold after:absolute after:inset-0">
                      {w.name}
                    </Link>
                    <p className="flex items-center gap-1.5 truncate text-[12.5px] text-ink-muted">
                      <Zap className="size-3 shrink-0" aria-hidden />
                      {triggerText(t, w.definition.trigger.entity, w.definition.trigger.event, w.definition.trigger.field)}
                      <span aria-hidden>·</span>
                      {t("auto.list.steps", { n: w.definition.steps.length })}
                    </p>
                  </div>
                  <div className="flex items-center gap-2">
                    <StateBadge w={w} />
                    {w.published_version !== null && w.has_draft_changes && <Badge tone="info">{t("auto.state.changes")}</Badge>}
                  </div>
                  <div className="w-full text-[12px] text-ink-subtle sm:w-44 sm:text-right">
                    <span className="font-mono tabular-nums">{t("auto.list.runs", { n: w.runs_total })}</span>
                    {w.runs_failed > 0 && <span className="ml-2 font-mono text-danger tabular-nums">{t("auto.list.failed", { n: w.runs_failed })}</span>}
                    <div>{w.last_run_at ? t("auto.list.lastRun", { when: formatRelative(new Date(w.last_run_at)) }) : t("auto.list.never")}</div>
                  </div>
                </li>
              );
            })}
          </ul>
        </Card>
      )}
      {d && <CreateDialog open={creating} onClose={() => setCreating(false)} catalog={d.catalog} />}
    </>
  );
}

function CreateDialog({ open, onClose, catalog }: { open: boolean; onClose: () => void; catalog: WorkflowCatalog }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const router = useRouter();
  const [name, setName] = useState("");
  const [recipe, setRecipe] = useState<string>("");
  const [entity, setEntity] = useState<EntityKey>("lead");
  const [event, setEvent] = useState("created");
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const events = catalog.entities.find((e) => e.entity === entity)?.events ?? [];
  const chosen = RECIPES.find((r) => r.key === recipe);

  const submit = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const definition = chosen ? chosen.definition : { trigger: { entity, event }, conditions: { mode: "all", rules: [] }, steps: [] };
      const w = await api<WorkflowDetail>("/api/v1/workflows", {
        method: "POST",
        body: { name: name.trim() || (chosen ? t(chosen.name) : ""), definition },
      });
      router.push(`/automation/workflow?id=${w.id}`);
    } catch (e) {
      setErrors(toFormErrors(e));
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("auto.new")}
      description={t("auto.newHint")}
      side
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("auto.cancel")}
          </Button>
          <Button variant="primary" loading={busy} onClick={submit}>
            {t("auto.createOpen")}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4 p-5"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1.5 text-[13px] font-medium">{t("auto.startFrom")}</legend>
          {[{ key: "", name: "auto.recipe.blank" as MessageKey, hint: "auto.recipe.blankHint" as MessageKey }, ...RECIPES].map((r) => (
            <label
              key={r.key}
              className={cn(
                "flex cursor-pointer items-start gap-3 rounded-md border p-3 transition-colors",
                recipe === r.key ? "border-accent bg-accent-soft/40" : "border-border hover:border-border-strong",
              )}
            >
              <input type="radio" name="recipe" className="mt-1 accent-[var(--accent)]" checked={recipe === r.key} onChange={() => setRecipe(r.key)} />
              <span>
                <span className="block text-[13.5px] font-medium">{t(r.name)}</span>
                <span className="block text-[12.5px] text-ink-muted">{t(r.hint)}</span>
              </span>
            </label>
          ))}
        </fieldset>
        <Field label={t("auto.name")} htmlFor="wf-name" error={errors.fields.name}>
          <Input id="wf-name" value={name} maxLength={120} placeholder={chosen ? t(chosen.name) : t("auto.namePlaceholder")} onChange={(e) => setName(e.target.value)} />
        </Field>
        {!chosen && (
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label={t("auto.trigger.record")} htmlFor="wf-entity">
              <Select
                id="wf-entity"
                value={entity}
                onChange={(e) => {
                  setEntity(e.target.value as EntityKey);
                  setEvent("created");
                }}
              >
                {catalog.entities.map((e) => (
                  <option key={e.entity} value={e.entity}>
                    {t(ENTITY_META[e.entity].label)}
                  </option>
                ))}
              </Select>
            </Field>
            <Field label={t("auto.trigger.event")} htmlFor="wf-event">
              <Select id="wf-event" value={event} onChange={(e) => setEvent(e.target.value)}>
                {events.map((ev) => (
                  <option key={ev} value={ev}>
                    {t(`auto.event.${ev}` as MessageKey, { what: t(`auto.entity.${entity}` as MessageKey) })}
                  </option>
                ))}
              </Select>
            </Field>
          </div>
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
