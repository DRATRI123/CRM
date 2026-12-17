"use client";

import { Suspense, useCallback, useEffect, useMemo, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArchiveRestore, Archive, ArrowDown, Blocks, ArrowLeft, ArrowUp, Eye, Pencil, Plus, Settings2, Trash2, X } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { ENTITY_META } from "@/components/custom/entity-fields";
import { FieldDialog, fieldTypeIcon } from "@/components/custom/field-dialog";
import { ModuleIcon } from "@/components/custom/module-icon";
import { ModuleSheet } from "@/components/custom/module-sheet";
import { RecordForm } from "@/components/custom/record-form";
import { Badge } from "@/components/ui/badge";
import { Button, buttonClass } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { CustomField, LayoutSection, ModuleDetail, ModuleList, RecordData } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { swap } from "@/lib/custom";
import { useResource } from "@/lib/use-resource";

type Tab = "fields" | "layout";

export default function BuildPage() {
  return (
    <Suspense>
      <Builder />
    </Suspense>
  );
}

function Builder() {
  const { t } = useI18n();
  const router = useRouter();
  const key = useSearchParams().get("m") ?? "";
  const { api, active, can } = useCompany();
  const allowed = can("custom.modules.manage");
  const fetcher = useCallback(() => api<ModuleDetail>(`/api/v1/custom/modules/${encodeURIComponent(key)}`), [api, key]);
  const res = useResource(active && allowed && key ? fetcher : null);
  const listFetcher = useCallback(() => api<ModuleList>("/api/v1/custom/modules"), [api]);
  const modules = useResource(active && allowed ? listFetcher : null);
  const [tab, setTab] = useState<Tab>("fields");
  const [settings, setSettings] = useState(false);
  const [editing, setEditing] = useState<CustomField | null | "new">(null);
  const [deleting, setDeleting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const m = res.data;
  const entity = m?.entity ? ENTITY_META[m.entity] : undefined;
  const setModule = (d: ModuleDetail) => res.setData(() => d);

  const act = async (fn: () => Promise<ModuleDetail>) => {
    setError(undefined);
    try {
      setModule(await fn());
    } catch (e) {
      setError(actionError(e, t("custom.error")));
    }
  };

  const removeModule = async () => {
    if (!m) return;
    setBusy(true);
    try {
      await api(`/api/v1/custom/modules/${m.id}`, { method: "DELETE" });
      router.push("/modules");
    } catch (e) {
      setError(actionError(e, t("custom.error")));
      setDeleting(false);
    } finally {
      setBusy(false);
    }
  };

  if (!allowed) return <Alert tone="info">{t("custom.noBuildAccess")}</Alert>;
  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!m)
    return (
      <Card>
        <SkeletonRows rows={5} />
      </Card>
    );

  const activeFields = m.fields.filter((f) => !f.archived_at);
  const archived = m.fields.filter((f) => f.archived_at);
  const move = (i: number, dir: -1 | 1) => {
    const ids = swap(activeFields.map((f) => f.id), i, i + dir);
    void act(() => api<ModuleDetail>(`/api/v1/custom/modules/${m.id}/fields/reorder`, { method: "POST", body: { ids } }));
  };

  return (
    <>
      <Link href="/modules" className="mb-3 inline-flex items-center gap-1 text-[13px] text-ink-muted hover:text-ink">
        <ArrowLeft className="size-3.5" aria-hidden />
        {t("nav.modules")}
      </Link>
      <PageHeader
        eyebrow={
          <span className="inline-flex items-center gap-2">
            {entity ? <span>{t("custom.entity.eyebrow")}</span> : <span className="font-mono">{m.key}</span>}
            {!m.is_active && <Badge tone="warning">{t("custom.module.off")}</Badge>}
          </span>
        }
        title={entity ? t("custom.entity.buildTitle", { name: t(entity.label) }) : t("custom.build.title", { name: m.plural_name })}
        description={entity ? t("custom.entity.buildHint") : (m.description ?? t("custom.build.subtitle"))}
        actions={
          entity ? (
            <Link href={entity.href} className={buttonClass("secondary")}>
              <Eye className="size-4" aria-hidden />
              {t("custom.entity.open", { name: t(entity.label) })}
            </Link>
          ) : (
            <>
              <Link href={`/modules/records?m=${m.key}`} className={buttonClass("secondary")}>
                <Eye className="size-4" aria-hidden />
                {t("custom.build.open")}
              </Link>
              <Button onClick={() => setSettings(true)}>
                <Settings2 className="size-4" aria-hidden />
                {t("custom.module.settings")}
              </Button>
            </>
          )
        }
      />
      {error && (
        <div className="mb-4">
          <Alert tone="danger">{error}</Alert>
        </div>
      )}
      <div className="mb-4 flex items-center justify-between gap-3">
        <Tabs<Tab>
          value={tab}
          onChange={setTab}
          label={t("custom.build.tabs")}
          items={[
            { key: "fields", label: t("custom.build.fields"), count: activeFields.length },
            { key: "layout", label: t("custom.build.layout") },
          ]}
        />
        {tab === "fields" && (
          <Button variant="primary" onClick={() => setEditing("new")}>
            <Plus className="size-4" aria-hidden />
            {t("custom.field.add")}
          </Button>
        )}
      </div>

      {tab === "fields" ? (
        <>
          <Card className="overflow-hidden">
            {activeFields.length === 0 ? (
              <EmptyState
                icon={Blocks}
                title={t("custom.build.noFields")}
                description={t("custom.build.noFieldsHint")}
                action={
                  <Button variant="primary" onClick={() => setEditing("new")}>
                    <Plus className="size-4" aria-hidden />
                    {t("custom.field.add")}
                  </Button>
                }
              />
            ) : (
              <ul className="divide-y divide-border">
                {activeFields.map((f, i) => {
                  const Icon = fieldTypeIcon[f.field_type];
                  return (
                    <li key={f.id} className="flex items-center gap-3 px-4 py-3">
                      <span className="grid size-8 shrink-0 place-items-center rounded-md bg-surface-sunken text-ink-muted">
                        <Icon className="size-4" aria-hidden />
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <button type="button" onClick={() => setEditing(f)} className="truncate text-[14px] font-medium hover:underline">
                            {f.label}
                          </button>
                          {m.title_field_key === f.key && <Badge tone="accent">{t("custom.build.titleBadge")}</Badge>}
                          {f.required && <Badge>{t("custom.build.required")}</Badge>}
                          {f.is_unique && <Badge>{t("custom.build.unique")}</Badge>}
                          {f.options.visible_if && <Badge tone="info">{t("custom.build.conditional")}</Badge>}
                        </div>
                        <p className="truncate text-[12px] text-ink-subtle">
                          <span className="font-mono">{f.key}</span> · {t(`custom.type.${f.field_type}` as MessageKey)}
                          {f.field_type === "formula" && f.options.formula && <span className="font-mono"> = {f.options.formula}</span>}
                        </p>
                      </div>
                      <div className="flex shrink-0 items-center">
                        <Button variant="ghost" size="icon" className="hidden sm:inline-flex" aria-label={t("custom.build.moveUp", { label: f.label })} disabled={i === 0} onClick={() => move(i, -1)}>
                          <ArrowUp className="size-4" aria-hidden />
                        </Button>
                        <Button variant="ghost" size="icon" className="hidden sm:inline-flex" aria-label={t("custom.build.moveDown", { label: f.label })} disabled={i === activeFields.length - 1} onClick={() => move(i, 1)}>
                          <ArrowDown className="size-4" aria-hidden />
                        </Button>
                        <Button variant="ghost" size="icon" aria-label={t("custom.field.edit", { label: f.label })} onClick={() => setEditing(f)}>
                          <Pencil className="size-4" aria-hidden />
                        </Button>
                        <Button
                          variant="ghost"
                          size="icon"
                          aria-label={t("custom.build.archive", { label: f.label })}
                          onClick={() => void act(() => api<ModuleDetail>(`/api/v1/custom/fields/${f.id}/archive`, { method: "POST" }))}
                        >
                          <Archive className="size-4" aria-hidden />
                        </Button>
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </Card>
          {archived.length > 0 && (
            <section className="mt-6">
              <h2 className="mb-2 text-[13px] font-semibold text-ink-muted">{t("custom.build.archived")}</h2>
              <Card>
                <ul className="divide-y divide-border">
                  {archived.map((f) => (
                    <ArchivedRow key={f.id} f={f} onRestore={() => void act(() => api<ModuleDetail>(`/api/v1/custom/fields/${f.id}/restore`, { method: "POST" }))} onDelete={() => act(() => api<ModuleDetail>(`/api/v1/custom/fields/${f.id}`, { method: "DELETE" }))} />
                  ))}
                </ul>
              </Card>
              <p className="mt-2 text-[12px] text-ink-subtle">{t("custom.build.archivedHint")}</p>
            </section>
          )}
          {!entity && (
            <section className="mt-10 rounded-lg border border-danger/30 p-4">
              <h2 className="text-[14px] font-semibold text-danger">{t("custom.build.dangerTitle")}</h2>
              <p className="mt-1 text-[13px] text-ink-muted">{t("custom.build.dangerHint", { n: m.record_count })}</p>
              <Button variant="danger" className="mt-3" onClick={() => setDeleting(true)}>
                <Trash2 className="size-4" aria-hidden />
                {t("custom.build.delete")}
              </Button>
            </section>
          )}
        </>
      ) : (
        <LayoutEditor module={m} onSaved={setModule} />
      )}

      <FieldDialog
        open={editing !== null}
        module={m}
        field={editing === "new" ? null : editing}
        modules={modules.data?.data ?? []}
        onClose={() => setEditing(null)}
        onSaved={setModule}
      />
      <ModuleSheet
        open={settings}
        module={m}
        onClose={() => setSettings(false)}
        onSaved={(d) => {
          setModule(d);
          if (d.key !== key) router.replace(`/modules/build?m=${d.key}`);
        }}
      />
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        onConfirm={() => void removeModule()}
        title={t("custom.build.deleteTitle", { name: m.plural_name })}
        description={t("custom.build.deleteHint", { n: m.record_count })}
        confirmLabel={t("custom.build.delete")}
        busy={busy}
      />
    </>
  );
}

function ArchivedRow({ f, onRestore, onDelete }: { f: CustomField; onRestore: () => void; onDelete: () => Promise<void> }) {
  const { t } = useI18n();
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const Icon = fieldTypeIcon[f.field_type];
  return (
    <li className="flex items-center gap-3 px-4 py-2.5 text-ink-muted">
      <Icon className="size-4 shrink-0" aria-hidden />
      <span className="min-w-0 flex-1 truncate text-[13.5px]">
        {f.label} <span className="font-mono text-[12px] text-ink-subtle">{f.key}</span>
      </span>
      <Button variant="ghost" size="sm" onClick={onRestore}>
        <ArchiveRestore className="size-3.5" aria-hidden />
        {t("custom.build.restore")}
      </Button>
      <Button variant="ghost" size="icon" aria-label={t("custom.build.deleteField", { label: f.label })} onClick={() => setConfirm(true)}>
        <Trash2 className="size-4" aria-hidden />
      </Button>
      <ConfirmDialog
        open={confirm}
        onClose={() => setConfirm(false)}
        onConfirm={async () => {
          setBusy(true);
          await onDelete();
          setBusy(false);
          setConfirm(false);
        }}
        title={t("custom.build.deleteFieldTitle", { label: f.label })}
        description={t("custom.build.deleteFieldHint")}
        confirmLabel={t("custom.build.deleteFieldButton")}
        busy={busy}
      />
    </li>
  );
}

/** Sections of the form, their columns and the order of fields, with a live preview. */
function LayoutEditor({ module, onSaved }: { module: ModuleDetail; onSaved: (m: ModuleDetail) => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const { members } = useMembers();
  const fields = useMemo(() => module.fields.filter((f) => !f.archived_at), [module.fields]);
  const [sections, setSections] = useState<LayoutSection[]>(() => (module.layout.length ? module.layout : [{ title: null, columns: 2, fields: [] }]));
  const [preview, setPreview] = useState<RecordData>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();
  const [saved, setSaved] = useState(false);
  useEffect(() => setSaved(false), [sections]);
  const placed = new Set(sections.flatMap((s) => s.fields));
  const unplaced = fields.filter((f) => !placed.has(f.key));
  const labelOf = (k: string) => fields.find((f) => f.key === k)?.label ?? k;
  const update = (i: number, s: Partial<LayoutSection>) => setSections((p) => p.map((x, j) => (j === i ? { ...x, ...s } : x)));
  const moveField = (si: number, fi: number, dir: -1 | 1) => {
    const s = sections[si];
    if (!s) return;
    const j = fi + dir;
    const key = s.fields[fi]!;
    if (j >= 0 && j < s.fields.length) {
      update(si, { fields: swap(s.fields, fi, j) });
    } else if (dir === -1 && si > 0) {
      setSections((p) => p.map((x, k) => (k === si ? { ...x, fields: x.fields.slice(1) } : k === si - 1 ? { ...x, fields: [...x.fields, key] } : x)));
    } else if (dir === 1 && si < sections.length - 1) {
      setSections((p) => p.map((x, k) => (k === si ? { ...x, fields: x.fields.slice(0, -1) } : k === si + 1 ? { ...x, fields: [key, ...x.fields] } : x)));
    }
  };
  const save = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const body = sections.map((s) => ({ ...s, title: s.title?.trim() || null }));
      onSaved(await api<ModuleDetail>(`/api/v1/custom/modules/${module.id}`, { method: "PATCH", body: { version: module.version, layout: body } }));
      setSaved(true);
    } catch (e) {
      setError(actionError(e, t("custom.error")));
    } finally {
      setBusy(false);
    }
  };
  const previewModule = { ...module, layout: sections.filter((s) => s.fields.length) };

  return (
    <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
      <div className="space-y-3">
        {sections.map((s, si) => (
          <Card key={si} className="p-3.5">
            <div className="flex items-center gap-2">
              <Input aria-label={t("custom.layout.sectionTitle")} placeholder={t("custom.layout.untitled")} value={s.title ?? ""} maxLength={60} onChange={(e) => update(si, { title: e.target.value })} className="h-8 text-[13.5px] font-medium" />
              <Select aria-label={t("custom.layout.columns")} value={String(s.columns)} onChange={(e) => update(si, { columns: Number(e.target.value) as 1 | 2 })} className="h-8 w-32 text-[13px]">
                <option value="2">{t("custom.layout.twoColumns")}</option>
                <option value="1">{t("custom.layout.oneColumn")}</option>
              </Select>
              <Button
                variant="ghost"
                size="icon"
                aria-label={t("custom.layout.removeSection")}
                disabled={sections.length === 1}
                onClick={() => setSections((p) => (si === 0 ? [{ ...p[1]!, fields: [...p[0]!.fields, ...p[1]!.fields] }, ...p.slice(2)] : p.flatMap((x, k) => (k === si ? [] : k === si - 1 ? [{ ...x, fields: [...x.fields, ...s.fields] }] : [x]))))}
              >
                <X className="size-4" aria-hidden />
              </Button>
            </div>
            <ul className="mt-2.5 space-y-1">
              {s.fields.length === 0 && <li className="rounded-md border border-dashed border-border px-3 py-2 text-[12.5px] text-ink-subtle">{t("custom.layout.emptySection")}</li>}
              {s.fields.map((k, fi) => (
                <li key={k} className="flex items-center gap-1 rounded-md bg-surface-sunken py-1 pr-1 pl-3 text-[13px]">
                  <span className="min-w-0 flex-1 truncate">{labelOf(k)}</span>
                  <Button variant="ghost" size="icon" className="size-7" aria-label={t("custom.build.moveUp", { label: labelOf(k) })} disabled={si === 0 && fi === 0} onClick={() => moveField(si, fi, -1)}>
                    <ArrowUp className="size-3.5" aria-hidden />
                  </Button>
                  <Button variant="ghost" size="icon" className="size-7" aria-label={t("custom.build.moveDown", { label: labelOf(k) })} disabled={si === sections.length - 1 && fi === s.fields.length - 1} onClick={() => moveField(si, fi, 1)}>
                    <ArrowDown className="size-3.5" aria-hidden />
                  </Button>
                  <Button variant="ghost" size="icon" className="size-7" aria-label={t("custom.layout.hide", { label: labelOf(k) })} onClick={() => update(si, { fields: s.fields.filter((x) => x !== k) })}>
                    <X className="size-3.5" aria-hidden />
                  </Button>
                </li>
              ))}
            </ul>
          </Card>
        ))}
        <Button variant="ghost" size="sm" onClick={() => setSections((p) => [...p, { title: "", columns: 2, fields: [] }])} disabled={sections.length >= 20}>
          <Plus className="size-3.5" aria-hidden />
          {t("custom.layout.addSection")}
        </Button>
        {unplaced.length > 0 && (
          <div className="rounded-lg border border-dashed border-border p-3">
            <p className="mb-2 text-[12.5px] text-ink-muted">{t("custom.layout.notOnForm")}</p>
            <div className="flex flex-wrap gap-1.5">
              {unplaced.map((f) => (
                <button key={f.key} type="button" onClick={() => update(sections.length - 1, { fields: [...(sections[sections.length - 1]?.fields ?? []), f.key] })} className="inline-flex h-7 items-center gap-1 rounded-full border border-border px-2.5 text-[12.5px] hover:border-border-strong">
                  <Plus className="size-3" aria-hidden />
                  {f.label}
                </button>
              ))}
            </div>
            <p className="mt-2 text-[12px] text-ink-subtle">{t("custom.layout.notOnFormHint")}</p>
          </div>
        )}
        {error && <Alert tone="danger">{error}</Alert>}
        <div className="flex items-center gap-3">
          <Button variant="primary" onClick={() => void save()} loading={busy}>
            {t("custom.layout.save")}
          </Button>
          {saved && <span className="text-[13px] text-success">{t("custom.layout.saved")}</span>}
        </div>
      </div>
      <div>
        <p className="mb-2 text-[12px] font-semibold tracking-wide text-ink-subtle uppercase">{t("custom.layout.preview")}</p>
        <Card className="p-5">
          <ModuleHeader module={module} />
          <RecordForm module={previewModule} values={preview} onChange={(k, v) => setPreview((p) => ({ ...p, [k]: v }))} errors={{}} labels={{}} onLabel={() => undefined} members={members} idPrefix="pv" />
        </Card>
      </div>
    </div>
  );
}

function ModuleHeader({ module }: { module: ModuleDetail }) {
  const { t } = useI18n();
  return (
    <div className="mb-5 flex items-center gap-3 border-b border-border pb-4">
      <ModuleIcon icon={module.icon} color={module.color} size="sm" />
      <div>
        <p className="text-[14px] font-semibold">{t("custom.record.new", { name: module.name })}</p>
        {!module.entity && <p className="font-mono text-[11.5px] text-ink-subtle">{module.number_prefix}-0001</p>}
      </div>
    </div>
  );
}
