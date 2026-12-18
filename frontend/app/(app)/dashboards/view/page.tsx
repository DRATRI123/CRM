"use client";

import { Suspense, useCallback, useState, type DragEvent } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, ArrowRight, Copy, GripVertical, Home, LayoutTemplate, Pencil, PieChart, Plus, Share2, Trash2, Undo2 } from "lucide-react";

import { WidgetEditor, type WidgetDraft } from "@/components/analytics/editor";
import { Menu, MenuItem, WidgetCard } from "@/components/analytics/widget";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { DashboardDetail, DashboardWidget, RangePreset, SourceInfo } from "@/lib/api";
import { PRESETS, WIDTHS, catalogLabel } from "@/lib/analytics";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { actionError, toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const SPAN: Record<number, string> = {
  3: "md:col-span-3 lg:col-span-3",
  4: "md:col-span-3 lg:col-span-4",
  6: "md:col-span-6 lg:col-span-6",
  8: "md:col-span-6 lg:col-span-8",
  12: "md:col-span-6 lg:col-span-12",
};

export default function DashboardViewPage() {
  return (
    <Suspense>
      <View />
    </Suspense>
  );
}

type LayoutItem = { id: string; width: DashboardWidget["width"]; height: DashboardWidget["height"] };

function View() {
  const { t } = useI18n();
  const { api, active, can } = useCompany();
  const router = useRouter();
  const id = useSearchParams().get("id");
  const fetcher = useCallback(() => api<DashboardDetail>(`/api/v1/dashboards/${id}`), [api, id]);
  const res = useResource(active && id ? fetcher : null);
  const catFetcher = useCallback(() => api<SourceInfo[]>("/api/v1/analytics/catalog"), [api]);
  const catalog = useResource(active ? catFetcher : null);
  const d = res.data;
  const [range, setRange] = useState<RangePreset | null>(null);
  const [editor, setEditor] = useState<{ widget: DashboardWidget | null } | null>(null);
  const [removing, setRemoving] = useState<DashboardWidget | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const [layout, setLayout] = useState<LayoutItem[] | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const run = async (fn: () => Promise<DashboardDetail | void>) => {
    setBusy(true);
    setError(null);
    try {
      const next = await fn();
      if (next) res.setData(() => next);
    } catch (e) {
      setError(actionError(e, t("an.actionFailed")));
    } finally {
      setBusy(false);
    }
  };

  if (!id) return <Alert tone="danger">{t("an.notFound")}</Alert>;
  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!d) {
    return (
      <Card>
        <SkeletonRows rows={4} />
      </Card>
    );
  }

  const sources = catalog.data ?? [];
  const canShare = can("analytics.dashboards.share") && d.can_edit;
  const byId = new Map(d.widgets.map((w) => [w.id, w]));
  const arranged: (DashboardWidget & { layout?: LayoutItem })[] = layout
    ? layout.map((l) => ({ ...byId.get(l.id)!, width: l.width, height: l.height, layout: l }))
    : d.widgets;

  const move = (from: number, to: number) => {
    if (!layout || to < 0 || to >= layout.length) return;
    const next = [...layout];
    const [x] = next.splice(from, 1);
    if (x) next.splice(to, 0, x);
    setLayout(next);
  };
  const resize = (i: number, patch: Partial<LayoutItem>) => setLayout((l) => l && l.map((x, j) => (j === i ? { ...x, ...patch } : x)));
  const onDrop = (e: DragEvent, to: number) => {
    e.preventDefault();
    if (!layout || !dragging) return;
    move(layout.findIndex((l) => l.id === dragging), to);
    setDragging(null);
  };

  const saveWidget = async (draft: WidgetDraft) => {
    const w = editor?.widget;
    const body = { title: draft.title, viz: draft.viz, spec: draft.spec, width: draft.width, height: draft.height };
    const next = w
      ? await api<DashboardDetail>(`/api/v1/dashboards/${d.id}/widgets/${w.id}`, { method: "PATCH", body: { ...body, version: w.version } })
      : await api<DashboardDetail>(`/api/v1/dashboards/${d.id}/widgets`, { method: "POST", body });
    res.setData(() => next);
    setEditor(null);
  };

  return (
    <>
      <PageHeader
        eyebrow={
          <button type="button" onClick={() => router.push("/dashboards")} className="hover:text-ink">
            {t("nav.dashboards")}
          </button>
        }
        title={d.name}
        description={d.description ?? undefined}
        actions={
          layout ? (
            <>
              <Button variant="ghost" onClick={() => setLayout(null)} disabled={busy}>
                <Undo2 className="size-4" />
                {t("common.cancel")}
              </Button>
              <Button
                variant="primary"
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    const next = await api<DashboardDetail>(`/api/v1/dashboards/${d.id}/layout`, { method: "PUT", body: { widgets: layout, version: d.version } });
                    setLayout(null);
                    return next;
                  })
                }
              >
                {t("an.saveLayout")}
              </Button>
            </>
          ) : (
            <>
              {d.is_shared && <Badge tone="info">{t("an.shared")}</Badge>}
              {d.is_home && (
                <Badge tone="success">
                  <Home className="size-3" aria-hidden />
                  {t("an.home")}
                </Badge>
              )}
              <Select aria-label={t("an.rangeOverride")} className="h-9 w-auto" value={range ?? ""} onChange={(e) => setRange((e.target.value || null) as RangePreset | null)}>
                <option value="">{t("an.asSaved")}</option>
                {PRESETS.filter((p) => p !== "custom").map((p) => (
                  <option key={p} value={p}>
                    {catalogLabel(t, "range", p)}
                  </option>
                ))}
              </Select>
              {d.can_edit && (
                <Button variant="primary" onClick={() => setEditor({ widget: null })} disabled={!catalog.data}>
                  <Plus className="size-4" />
                  {t("an.addWidget")}
                </Button>
              )}
              <Menu label={t("an.dashboardActions")}>
                {(close) => (
                  <>
                    {d.can_edit && d.widgets.length > 1 && (
                      <MenuItem
                        icon={LayoutTemplate}
                        onClick={() => {
                          close();
                          setLayout(d.widgets.map((w) => ({ id: w.id, width: w.width, height: w.height })));
                        }}
                      >
                        {t("an.arrange")}
                      </MenuItem>
                    )}
                    {!d.is_home && (
                      <MenuItem
                        icon={Home}
                        onClick={() => {
                          close();
                          void run(async () => {
                            await api(`/api/v1/dashboards/${d.id}/home`, { method: "PUT" });
                            return { ...d, is_home: true };
                          });
                        }}
                      >
                        {t("an.makeHome")}
                      </MenuItem>
                    )}
                    {canShare && (
                      <MenuItem
                        icon={Share2}
                        onClick={() => {
                          close();
                          void run(() => api<DashboardDetail>(`/api/v1/dashboards/${d.id}`, { method: "PATCH", body: { is_shared: !d.is_shared, version: d.version } }));
                        }}
                      >
                        {d.is_shared ? t("an.unshare") : t("an.share")}
                      </MenuItem>
                    )}
                    {d.can_edit && (
                      <MenuItem
                        icon={Pencil}
                        onClick={() => {
                          close();
                          setRenaming(true);
                        }}
                      >
                        {t("an.rename")}
                      </MenuItem>
                    )}
                    <MenuItem
                      icon={Copy}
                      onClick={() => {
                        close();
                        void run(async () => {
                          const copy = await api<DashboardDetail>("/api/v1/dashboards", { method: "POST", body: { copy_from: d.id } });
                          router.push(`/dashboards/view?id=${copy.id}`);
                        });
                      }}
                    >
                      {t("an.duplicate")}
                    </MenuItem>
                    {d.can_edit && (
                      <MenuItem
                        icon={Trash2}
                        danger
                        onClick={() => {
                          close();
                          setDeleting(true);
                        }}
                      >
                        {t("an.deleteDashboard")}
                      </MenuItem>
                    )}
                  </>
                )}
              </Menu>
            </>
          )
        }
      />
      {error && (
        <div className="mb-4">
          <Alert tone="danger">{error}</Alert>
        </div>
      )}
      {layout && <p className="mb-3 text-[12.5px] text-ink-muted">{t("an.arrangeHint")}</p>}
      {d.widgets.length === 0 ? (
        <Card>
          <EmptyState
            icon={PieChart}
            title={t("an.noWidgets")}
            description={d.can_edit ? t("an.noWidgetsHint") : t("an.noWidgetsReadOnly")}
            action={
              d.can_edit ? (
                <Button variant="primary" onClick={() => setEditor({ widget: null })} disabled={!catalog.data}>
                  <Plus className="size-4" />
                  {t("an.addWidget")}
                </Button>
              ) : undefined
            }
          />
        </Card>
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-6 lg:grid-cols-12">
          {arranged.map((w, i) => (
            <div
              key={w.id}
              className={cn("col-span-1", SPAN[w.width], layout && "rounded-xl", dragging === w.id && "opacity-50")}
              draggable={!!layout}
              onDragStart={() => setDragging(w.id)}
              onDragEnd={() => setDragging(null)}
              onDragOver={(e) => layout && e.preventDefault()}
              onDrop={(e) => onDrop(e, i)}
            >
              <WidgetCard
                title={w.title}
                spec={w.spec}
                viz={w.viz}
                height={w.height}
                available={w.available}
                source={sources.find((s) => s.key === w.spec.source)}
                range={range}
                onEdit={d.can_edit && w.available && catalog.data ? () => setEditor({ widget: w }) : undefined}
                onRemove={d.can_edit ? () => setRemoving(w) : undefined}
                editing={
                  layout ? (
                    <div className="flex shrink-0 items-center gap-1">
                      <span className="cursor-grab text-ink-subtle" title={t("an.drag")} aria-hidden>
                        <GripVertical className="size-4" />
                      </span>
                      <Button variant="ghost" size="icon" aria-label={t("an.moveEarlier")} disabled={i === 0} onClick={() => move(i, i - 1)}>
                        <ArrowLeft className="size-4" />
                      </Button>
                      <Button variant="ghost" size="icon" aria-label={t("an.moveLater")} disabled={i === arranged.length - 1} onClick={() => move(i, i + 1)}>
                        <ArrowRight className="size-4" />
                      </Button>
                      <Select aria-label={t("an.f.width")} className="h-8 w-auto text-[12px]" value={String(w.width)} onChange={(e) => resize(i, { width: Number(e.target.value) as LayoutItem["width"] })}>
                        {WIDTHS.map((x) => (
                          <option key={x} value={x}>
                            {t(`an.width.${x}` as "an.width.3")}
                          </option>
                        ))}
                      </Select>
                      <Select aria-label={t("an.f.height")} className="h-8 w-auto text-[12px]" value={String(w.height)} onChange={(e) => resize(i, { height: Number(e.target.value) as LayoutItem["height"] })}>
                        {[1, 2, 3].map((x) => (
                          <option key={x} value={x}>
                            {t(`an.height.${x}` as "an.height.1")}
                          </option>
                        ))}
                      </Select>
                    </div>
                  ) : undefined
                }
              />
            </div>
          ))}
        </div>
      )}
      {editor && catalog.data && (
        <WidgetEditor
          catalog={catalog.data}
          initial={editor.widget ? { title: editor.widget.title, viz: editor.widget.viz, spec: editor.widget.spec, width: editor.widget.width, height: editor.widget.height } : null}
          onClose={() => setEditor(null)}
          onSave={saveWidget}
        />
      )}
      <ConfirmDialog
        open={!!removing}
        onClose={() => setRemoving(null)}
        title={t("an.removeWidget")}
        description={t("an.removeWidgetHint", { title: removing?.title ?? "" })}
        confirmLabel={t("an.remove")}
        busy={busy}
        onConfirm={() =>
          void run(async () => {
            const next = await api<DashboardDetail>(`/api/v1/dashboards/${d.id}/widgets/${removing!.id}`, { method: "DELETE" });
            setRemoving(null);
            return next;
          })
        }
      />
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        title={t("an.deleteDashboard")}
        description={t("an.deleteHint", { name: d.name })}
        confirmLabel={t("an.deleteDashboard")}
        busy={busy}
        onConfirm={() =>
          void run(async () => {
            await api(`/api/v1/dashboards/${d.id}`, { method: "DELETE" });
            router.push("/dashboards");
          })
        }
      />
      {renaming && <RenameDialog d={d} onClose={() => setRenaming(false)} onDone={(next) => res.setData(() => next)} />}
    </>
  );
}

function RenameDialog({ d, onClose, onDone }: { d: DashboardDetail; onClose: () => void; onDone: (d: DashboardDetail) => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [name, setName] = useState(d.name);
  const [description, setDescription] = useState(d.description ?? "");
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [form, setForm] = useState<string | undefined>();
  const [busy, setBusy] = useState(false);
  const save = async () => {
    setBusy(true);
    try {
      const next = await api<DashboardDetail>(`/api/v1/dashboards/${d.id}`, { method: "PATCH", body: { name, description: description.trim() || null, version: d.version } });
      onDone(next);
      onClose();
    } catch (e) {
      const f = toFormErrors(e);
      setErrors(f.fields);
      setForm(f.form);
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onClose={onClose}
      title={t("an.rename")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={save} disabled={busy}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {form && <Alert tone="danger">{form}</Alert>}
        <Field label={t("an.f.name")} htmlFor="rn-name" error={errors.name}>
          <Input id="rn-name" value={name} maxLength={120} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label={t("an.f.description")} htmlFor="rn-desc" error={errors.description}>
          <Input id="rn-desc" value={description} maxLength={500} onChange={(e) => setDescription(e.target.value)} />
        </Field>
      </div>
    </Dialog>
  );
}
