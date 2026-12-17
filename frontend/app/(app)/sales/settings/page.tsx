"use client";

import { useState } from "react";
import { ArrowDown, ArrowUp, Check, GitBranch, Plus, Star, Trash2 } from "lucide-react";

import { usePipelines } from "@/components/sales/hooks";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Pipeline, Stage } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { stageTone } from "@/lib/sales";

/** One stage row: name and probability are saved when the field loses focus. */
function StageRow({
  stage,
  first,
  last,
  busy,
  onSave,
  onMove,
  onDelete,
}: {
  stage: Stage;
  first: boolean;
  last: boolean;
  busy: boolean;
  onSave: (patch: { name?: string; probability?: number }) => Promise<boolean>;
  onMove: (d: -1 | 1) => void;
  onDelete: () => void;
}) {
  const { t } = useI18n();
  const [name, setName] = useState(stage.name);
  const [prob, setProb] = useState(String(stage.probability));
  const [seen, setSeen] = useState(stage.version);
  if (seen !== stage.version) {
    setSeen(stage.version);
    setName(stage.name);
    setProb(String(stage.probability));
  }
  const commitName = async () => {
    const v = name.trim();
    if (!v || v === stage.name) return setName(stage.name);
    if (!(await onSave({ name: v }))) setName(stage.name);
  };
  const commitProb = async () => {
    const n = Number(prob);
    if (!Number.isInteger(n) || n < 0 || n > 100 || n === stage.probability) return setProb(String(stage.probability));
    if (!(await onSave({ probability: n }))) setProb(String(stage.probability));
  };
  return (
    <li className="grid grid-cols-[auto_1fr_auto] items-center gap-2 px-4 py-2.5 sm:grid-cols-[auto_minmax(0,1fr)_92px_auto_auto] sm:gap-3">
      <div className="flex flex-col">
        <button type="button" className="text-ink-subtle hover:text-ink disabled:opacity-30" disabled={first || busy} onClick={() => onMove(-1)} aria-label={t("sales.settings.moveUp", { name: stage.name })}>
          <ArrowUp className="size-3.5" />
        </button>
        <button type="button" className="text-ink-subtle hover:text-ink disabled:opacity-30" disabled={last || busy} onClick={() => onMove(1)} aria-label={t("sales.settings.moveDown", { name: stage.name })}>
          <ArrowDown className="size-3.5" />
        </button>
      </div>
      <Input value={name} maxLength={60} onChange={(e) => setName(e.target.value)} onBlur={() => void commitName()} aria-label={t("sales.settings.stageName")} className="h-8 text-[13.5px]" />
      <div className="col-start-2 flex items-center gap-1.5 sm:col-start-auto">
        {stage.kind === "open" ? (
          <>
            <Input
              value={prob}
              inputMode="numeric"
              onChange={(e) => setProb(e.target.value)}
              onBlur={() => void commitProb()}
              aria-label={t("sales.settings.probability", { name: stage.name })}
              className="h-8 w-16 text-right font-mono text-[13px]"
            />
            <span className="text-[12px] text-ink-subtle">%</span>
          </>
        ) : (
          <span className="font-mono text-[13px] text-ink-subtle">{stage.probability}%</span>
        )}
      </div>
      <div className="col-start-2 flex items-center gap-2 sm:col-start-auto">
        <Badge tone={stageTone[stage.kind]}>{t(`sales.kind.${stage.kind}`)}</Badge>
        <span className="text-[12px] whitespace-nowrap text-ink-subtle">{stage.opportunity_count === 1 ? t("sales.settings.inUseOne") : t("sales.settings.inUse", { n: String(stage.opportunity_count) })}</span>
      </div>
      <Button variant="ghost" size="icon" className="col-start-3 row-start-1 sm:col-start-auto sm:row-start-auto" onClick={onDelete} disabled={busy} aria-label={t("common.deleteItem", { name: stage.name })}>
        <Trash2 className="size-4" />
      </Button>
    </li>
  );
}

function PipelineCard({ pipeline, onChange, onDeleted }: { pipeline: Pipeline; onChange: (p: Pipeline) => void; onDeleted: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [name, setName] = useState(pipeline.name);
  const [seen, setSeen] = useState(pipeline.version);
  const [newStage, setNewStage] = useState("");
  const [deletingStage, setDeletingStage] = useState<Stage | null>(null);
  const [deleting, setDeleting] = useState(false);
  if (seen !== pipeline.version) {
    setSeen(pipeline.version);
    setName(pipeline.name);
  }

  const run = async (fn: () => Promise<Pipeline | null>): Promise<boolean> => {
    setBusy(true);
    setError(undefined);
    try {
      const p = await fn();
      if (p) onChange(p);
      return true;
    } catch (e) {
      const fe = toFormErrors(e);
      setError(fe.form ?? Object.values(fe.fields).join(" "));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const patch = (body: Record<string, unknown>) =>
    run(() => api<Pipeline>(`/api/v1/pipelines/${pipeline.id}`, { method: "PATCH", body: { version: pipeline.version, ...body } }));

  const move = (i: number, d: -1 | 1) => {
    const ids = pipeline.stages.map((s) => s.id);
    const [a, b] = [ids[i], ids[i + d]];
    if (!a || !b) return;
    ids[i] = b;
    ids[i + d] = a;
    void run(() => api<Pipeline>(`/api/v1/pipelines/${pipeline.id}/stage-order`, { method: "PUT", body: { stage_ids: ids } }));
  };

  const addStage = async () => {
    const v = newStage.trim();
    if (!v) return;
    if (await run(() => api<Pipeline>(`/api/v1/pipelines/${pipeline.id}/stages`, { method: "POST", body: { name: v, kind: "open", probability: 50 } }))) setNewStage("");
  };

  const removeStage = async () => {
    const s = deletingStage;
    setDeletingStage(null);
    if (s) await run(() => api<Pipeline>(`/api/v1/pipeline-stages/${s.id}`, { method: "DELETE" }));
  };

  const removePipeline = async () => {
    setBusy(true);
    try {
      await api(`/api/v1/pipelines/${pipeline.id}`, { method: "DELETE" });
      setDeleting(false);
      onDeleted();
    } catch (e) {
      setDeleting(false);
      setError(toFormErrors(e).form);
    } finally {
      setBusy(false);
    }
  };

  const commitName = async () => {
    const v = name.trim();
    if (!v || v === pipeline.name) return setName(pipeline.name);
    if (!(await patch({ name: v }))) setName(pipeline.name);
  };

  return (
    <Card className={cn(!pipeline.is_active && "opacity-75")}>
      <div className="flex flex-col gap-3 border-b border-border px-4 py-3 sm:flex-row sm:items-center">
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <Input value={name} maxLength={80} onChange={(e) => setName(e.target.value)} onBlur={() => void commitName()} aria-label={t("sales.settings.pipelineName")} className="h-9 max-w-xs text-[15px] font-semibold" />
          {pipeline.is_default && (
            <Badge tone="info">
              <Star className="size-3" aria-hidden />
              {t("sales.settings.default")}
            </Badge>
          )}
          {!pipeline.is_active && <Badge>{t("sales.settings.inactive")}</Badge>}
        </div>
        <div className="flex flex-wrap gap-2">
          {!pipeline.is_default && pipeline.is_active && (
            <Button variant="secondary" size="sm" onClick={() => void patch({ is_default: true })} disabled={busy}>
              <Star className="size-3.5" aria-hidden />
              {t("sales.settings.makeDefault")}
            </Button>
          )}
          {!pipeline.is_default && (
            <Button variant="secondary" size="sm" onClick={() => void patch({ is_active: !pipeline.is_active })} disabled={busy}>
              {pipeline.is_active ? t("sales.settings.deactivate") : t("sales.settings.activate")}
            </Button>
          )}
          {!pipeline.is_default && (
            <Button variant="ghost" size="sm" onClick={() => setDeleting(true)} disabled={busy}>
              <Trash2 className="size-3.5" aria-hidden />
              {t("common.delete")}
            </Button>
          )}
        </div>
      </div>
      {error && (
        <div className="px-4 pt-3">
          <Alert tone="danger">{error}</Alert>
        </div>
      )}
      <ol className="divide-y divide-border">
        {pipeline.stages.map((s, i) => (
          <StageRow
            key={s.id}
            stage={s}
            first={i === 0}
            last={i === pipeline.stages.length - 1}
            busy={busy}
            onMove={(d) => move(i, d)}
            onDelete={() => setDeletingStage(s)}
            onSave={(body) => run(() => api<Pipeline>(`/api/v1/pipeline-stages/${s.id}`, { method: "PATCH", body: { version: s.version, ...body } }))}
          />
        ))}
      </ol>
      <form
        className="flex gap-2 border-t border-border px-4 py-3"
        onSubmit={(e) => {
          e.preventDefault();
          void addStage();
        }}
      >
        <Input value={newStage} maxLength={60} onChange={(e) => setNewStage(e.target.value)} placeholder={t("sales.settings.newStage")} aria-label={t("sales.settings.newStage")} className="h-8 text-[13.5px]" />
        <Button type="submit" variant="secondary" size="sm" disabled={!newStage.trim() || busy}>
          <Plus className="size-3.5" aria-hidden />
          {t("sales.settings.addStage")}
        </Button>
      </form>
      <ConfirmDialog
        open={!!deletingStage}
        onClose={() => setDeletingStage(null)}
        onConfirm={() => void removeStage()}
        title={t("sales.settings.deleteStage")}
        description={t("sales.settings.deleteStageConfirm", { name: deletingStage?.name ?? "" })}
        confirmLabel={t("common.delete")}
        busy={busy}
      />
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        onConfirm={() => void removePipeline()}
        title={t("sales.settings.deletePipeline")}
        description={t("sales.settings.deletePipelineConfirm", { name: pipeline.name })}
        confirmLabel={t("common.delete")}
        busy={busy}
      />
    </Card>
  );
}

function NewPipelineDialog({ open, onClose, pipelines, onCreated }: { open: boolean; onClose: () => void; pipelines: Pipeline[]; onCreated: (p: Pipeline) => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [name, setName] = useState("");
  const [from, setFrom] = useState("");
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const source = pipelines.find((p) => p.id === from) ?? pipelines.find((p) => p.is_default) ?? pipelines[0];

  const submit = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const stages = source
        ? source.stages.map((s) => ({ name: s.name, kind: s.kind, probability: s.probability }))
        : [
            { name: t("sales.settings.stageOpen"), kind: "open", probability: 50 },
            { name: t("sales.kind.won"), kind: "won" },
            { name: t("sales.kind.lost"), kind: "lost" },
          ];
      const p = await api<Pipeline>("/api/v1/pipelines", { method: "POST", body: { name: name.trim(), stages } });
      onCreated(p);
      setName("");
      onClose();
    } catch (e) {
      setErrors(toFormErrors(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("sales.settings.newPipeline")}
      description={t("sales.settings.newPipelineHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => void submit()} loading={busy} disabled={!name.trim()}>
            {t("sales.settings.create")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <Field label={t("sales.settings.pipelineName")} htmlFor="pipeline-name" error={fieldMessage(t("sales.settings.pipelineName"), errors.fields.name ?? errors.fields.stages)}>
          <Input id="pipeline-name" value={name} maxLength={80} onChange={(e) => setName(e.target.value)} />
        </Field>
        {pipelines.length > 0 && (
          <Field label={t("sales.settings.copyStages")} htmlFor="pipeline-from">
            <Select id="pipeline-from" value={source?.id ?? ""} onChange={(e) => setFrom(e.target.value)}>
              {pipelines.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name} ({p.stages.length})
                </option>
              ))}
            </Select>
          </Field>
        )}
      </div>
    </Dialog>
  );
}

export default function SalesSettingsPage() {
  const { t } = useI18n();
  const { can } = useCompany();
  const allowed = can("sales.pipelines.manage");
  const { data, error, loading, setData, reload } = usePipelines();
  const [creating, setCreating] = useState(false);

  const replace = (p: Pipeline) =>
    setData((list) => {
      const rest = (list ?? []).map((x) => (p.is_default && x.id !== p.id ? { ...x, is_default: false } : x));
      return rest.some((x) => x.id === p.id) ? rest.map((x) => (x.id === p.id ? p : x)) : [...rest, p];
    });

  return (
    <>
      <PageHeader
        eyebrow={t("nav.section.sales")}
        title={t("nav.salesSettings")}
        description={t("sales.settings.subtitle")}
        actions={
          allowed && (
            <Button variant="primary" onClick={() => setCreating(true)}>
              <Plus className="size-4" aria-hidden />
              {t("sales.settings.newPipeline")}
            </Button>
          )
        }
      />
      {!allowed ? (
        <Alert tone="info">{t("sales.noAccess")}</Alert>
      ) : error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : loading && !data ? (
        <Card>
          <SkeletonRows rows={6} />
        </Card>
      ) : !data?.length ? (
        <Card>
          <EmptyState icon={GitBranch} title={t("sales.settings.empty")} />
        </Card>
      ) : (
        <div className="flex flex-col gap-4">
          <p className="flex items-center gap-1.5 text-[12.5px] text-ink-subtle">
            <Check className="size-3.5" aria-hidden />
            {t("sales.settings.autosave")}
          </p>
          {data.map((p) => (
            <PipelineCard key={p.id} pipeline={p} onChange={replace} onDeleted={() => void reload()} />
          ))}
        </div>
      )}
      <NewPipelineDialog open={creating} onClose={() => setCreating(false)} pipelines={data ?? []} onCreated={replace} />
    </>
  );
}
