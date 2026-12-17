"use client";

import { Suspense, useCallback, useEffect, useMemo, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowDown, ArrowLeft, ArrowUp, Bookmark, Inbox, Plus, Search, Settings2, SlidersHorizontal, Share2, Trash2, X } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { Pager } from "@/components/crm/pager";
import { FieldValue } from "@/components/custom/field-value";
import { ModuleIcon } from "@/components/custom/module-icon";
import { RecordSheet } from "@/components/custom/record-sheet";
import { useColumns, ViewDialog } from "@/components/custom/view-dialog";
import { Badge } from "@/components/ui/badge";
import { Button, buttonClass } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import type { CustomRecord, ModuleDetail, RecordPage, SavedView, ViewConfig, ViewList } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { defaultColumns, EMPTY_VIEW, formatRow, needsValue, rowToneClass, sanitizeView, toneClass } from "@/lib/custom";
import { actionError, fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

export default function RecordsPage() {
  return (
    <Suspense>
      <Records />
    </Suspense>
  );
}

function Records() {
  const { t } = useI18n();
  const key = useSearchParams().get("m") ?? "";
  const { api, active, can } = useCompany();
  const allowed = can("custom.records.view");
  const fetcher = useCallback(() => api<ModuleDetail>(`/api/v1/custom/modules/${encodeURIComponent(key)}`), [api, key]);
  const res = useResource(active && allowed && key ? fetcher : null);
  if (!allowed) return <Alert tone="info">{t("custom.noAccess")}</Alert>;
  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!res.data)
    return (
      <Card>
        <SkeletonRows rows={6} />
      </Card>
    );
  return <RecordList key={res.data.id} module={res.data} />;
}

function RecordList({ module: m }: { module: ModuleDetail }) {
  const { t, formatDate } = useI18n();
  const router = useRouter();
  const { api } = useCompany();
  const { members, nameOf } = useMembers();
  const fields = useMemo(() => m.fields.filter((f) => !f.archived_at), [m.fields]);
  const columns = useColumns(fields);
  const viewsFetcher = useCallback(() => api<ViewList>(`/api/v1/custom/modules/${m.id}/views`), [api, m.id]);
  const views = useResource(viewsFetcher);
  const [viewId, setViewId] = useState<string>("");
  const [config, setConfig] = useState<ViewConfig>(EMPTY_VIEW);
  const [q, setQ] = useState("");
  const [debounced, setDebounced] = useState("");
  const [page, setPage] = useState(1);
  const [customising, setCustomising] = useState(false);
  const [creating, setCreating] = useState(false);
  const [saving, setSaving] = useState(false);
  const [deletingView, setDeletingView] = useState<SavedView | null>(null);
  const [error, setError] = useState<string>();
  useEffect(() => {
    const h = setTimeout(() => {
      setDebounced(q.trim());
      setPage(1);
    }, 250);
    return () => clearTimeout(h);
  }, [q]);

  const current = views.data?.data.find((v) => v.id === viewId) ?? null;
  const dirty = current ? JSON.stringify(sanitizeView(current.config, fields)) !== JSON.stringify(config) : JSON.stringify(config) !== JSON.stringify(EMPTY_VIEW);
  const choose = (v: SavedView | null) => {
    setViewId(v?.id ?? "");
    setConfig(v ? sanitizeView(v.config, fields) : EMPTY_VIEW);
    setPage(1);
  };
  const shown = config.columns.length ? config.columns : defaultColumns(fields, m.title_field_key);
  const sort = config.sort;

  const listFetcher = useCallback(
    () =>
      api<RecordPage>(
        `/api/v1/custom/modules/${m.id}/records${query({
          q: debounced,
          filters: config.filters.length ? JSON.stringify(config.filters) : undefined,
          sort: sort?.field,
          dir: sort?.dir,
          page,
          per_page: 25,
        })}`,
      ),
    [api, m.id, debounced, config.filters, sort, page],
  );
  const list = useResource(listFetcher);
  const d = list.data;
  const filtered = !!(debounced || config.filters.length);

  const sortBy = (k: string) => {
    setConfig((c) => ({ ...c, sort: c.sort?.field === k ? (c.sort.dir === "asc" ? { field: k, dir: "desc" } : null) : { field: k, dir: "asc" } }));
    setPage(1);
  };

  const saveCurrent = async () => {
    if (!current) return;
    setError(undefined);
    try {
      const v = await api<SavedView>(`/api/v1/custom/views/${current.id}`, { method: "PATCH", body: { version: current.version, config } });
      views.setData((p) => p && { ...p, data: p.data.map((x) => (x.id === v.id ? v : x)) });
    } catch (e) {
      setError(actionError(e, t("custom.error")));
    }
  };

  const cell = (r: CustomRecord, k: string) => {
    switch (k) {
      case "number":
        return <span className="font-mono text-[12.5px] text-ink-muted">{r.key}</span>;
      case "title":
        return (
          <Link href={`/modules/record?id=${r.id}`} className="font-medium after:absolute after:inset-0 hover:underline">
            {r.title}
          </Link>
        );
      case "owner":
        return <span>{r.owner_name ?? "—"}</span>;
      case "created_at":
      case "updated_at":
        return <span className="whitespace-nowrap">{formatDate(new Date(r[k]))}</span>;
      default: {
        const f = fields.find((x) => x.key === k);
        return f ? <FieldValue field={f} value={r.data[k]} refs={d?.refs} compact /> : null;
      }
    }
  };
  const labelOf = (k: string) => columns.find((c) => c.key === k)?.label ?? k;
  const describe = (c: ViewConfig["filters"][number]) => {
    const col = columns.find((x) => x.key === c.field);
    let v = "";
    if (needsValue(c.op)) {
      const vals = Array.isArray(c.value) ? c.value : [c.value];
      v = vals
        .map((x) => {
          const choice = col?.field?.options.choices?.find((ch) => ch.value === x);
          if (choice) return choice.label;
          if (col?.kind === "boolean") return x ? t("custom.value.yes") : t("custom.value.no");
          if (col?.kind === "user" || col?.kind === "builtin_owner") return nameOf(x);
          return String(x);
        })
        .join(", ");
    }
    return `${col?.label ?? c.field} ${t(`custom.op.${c.op}` as MessageKey)}${v ? ` ${v}` : ""}`;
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
            <ModuleIcon icon={m.icon} color={m.color} size="sm" />
            {!m.is_active && <Badge tone="warning">{t("custom.module.off")}</Badge>}
          </span>
        }
        title={m.plural_name}
        description={m.description ?? undefined}
        actions={
          <>
            {m.can_manage && (
              <Link href={`/modules/build?m=${m.key}`} className={buttonClass("secondary")}>
                <Settings2 className="size-4" aria-hidden />
                {t("custom.hub.build")}
              </Link>
            )}
            {d?.can_create && (
              <Button variant="primary" onClick={() => setCreating(true)}>
                <Plus className="size-4" aria-hidden />
                {t("custom.record.new", { name: m.name })}
              </Button>
            )}
          </>
        }
      />
      {!m.is_active && (
        <div className="mb-4">
          <Alert tone="info">{t("custom.module.offHint")}</Alert>
        </div>
      )}

      <div className="mb-3 flex items-center gap-1 overflow-x-auto border-b border-border" role="tablist" aria-label={t("custom.view.views")}>
        {[null, ...(views.data?.data ?? [])].map((v) => {
          const on = (v?.id ?? "") === viewId;
          return (
            <button
              key={v?.id ?? "all"}
              type="button"
              role="tab"
              aria-selected={on}
              onClick={() => choose(v)}
              className={cn("-mb-px flex h-9 shrink-0 items-center gap-1.5 border-b-2 px-3 text-[13px] whitespace-nowrap", on ? "border-accent font-medium text-ink" : "border-transparent text-ink-muted hover:text-ink")}
            >
              {v?.is_shared && <Share2 className="size-3" aria-label={t("custom.view.shared")} />}
              {v ? v.name : t("custom.view.all")}
            </button>
          );
        })}
      </div>

      <div className="mb-3 flex flex-col gap-2 sm:flex-row sm:items-center">
        <div className="relative sm:w-72">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
          <Input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("custom.record.search", { name: m.plural_name.toLowerCase() })} aria-label={t("custom.record.search", { name: m.plural_name.toLowerCase() })} className="pl-9" />
        </div>
        <div className="flex flex-wrap items-center gap-2 sm:ml-auto">
          <Button onClick={() => setCustomising(true)}>
            <SlidersHorizontal className="size-4" aria-hidden />
            {t("custom.view.customise")}
            {config.filters.length > 0 && <span className="rounded-full bg-accent px-1.5 font-mono text-[10.5px] leading-4 text-accent-ink">{config.filters.length}</span>}
          </Button>
          {dirty && current?.can_edit && (
            <Button onClick={() => void saveCurrent()}>
              <Bookmark className="size-4" aria-hidden />
              {t("custom.view.update")}
            </Button>
          )}
          {dirty && (
            <Button variant="ghost" onClick={() => setSaving(true)}>
              <Bookmark className="size-4" aria-hidden />
              {t("custom.view.saveAs")}
            </Button>
          )}
          {current?.can_edit && !dirty && (
            <Button variant="ghost" size="icon" aria-label={t("custom.view.delete", { name: current.name })} onClick={() => setDeletingView(current)}>
              <Trash2 className="size-4" aria-hidden />
            </Button>
          )}
        </div>
      </div>
      {config.filters.length > 0 && (
        <div className="mb-3 flex flex-wrap gap-1.5">
          {config.filters.map((f, i) => (
            <span key={i} className="inline-flex h-7 items-center gap-1 rounded-full border border-border bg-surface-raised pr-1 pl-3 text-[12.5px]">
              {describe(f)}
              <button
                type="button"
                className="grid size-5 place-items-center rounded-full text-ink-subtle hover:bg-surface-sunken hover:text-ink"
                aria-label={t("custom.view.removeFilter", { filter: describe(f) })}
                onClick={() => {
                  setConfig((c) => ({ ...c, filters: c.filters.filter((_, j) => j !== i) }));
                  setPage(1);
                }}
              >
                <X className="size-3" aria-hidden />
              </button>
            </span>
          ))}
        </div>
      )}
      {error && (
        <div className="mb-3">
          <Alert tone="danger">{error}</Alert>
        </div>
      )}

      {list.error ? (
        <Alert tone="danger">{actionError(list.error, t("custom.error"))}</Alert>
      ) : !d ? (
        <Card>
          <SkeletonRows rows={6} />
        </Card>
      ) : d.data.length === 0 ? (
        <Card>
          <EmptyState
            icon={filtered ? Search : Inbox}
            title={filtered ? t("custom.record.noMatch") : t("custom.record.empty", { name: m.plural_name.toLowerCase() })}
            description={filtered ? t("custom.record.noMatchHint") : d.can_create ? t("custom.record.emptyHint") : undefined}
            action={
              !filtered &&
              d.can_create && (
                <Button variant="primary" onClick={() => setCreating(true)}>
                  <Plus className="size-4" aria-hidden />
                  {t("custom.record.new", { name: m.name })}
                </Button>
              )
            }
          />
        </Card>
      ) : (
        <Card className="overflow-hidden">
          <div className="overflow-x-auto">
            <table className="w-full text-[13.5px]">
              <thead>
                <tr className="border-b border-border bg-surface-sunken/60 text-left text-[12px] text-ink-muted">
                  {shown.map((k) => (
                    <th key={k} scope="col" className="px-3 py-2 font-medium whitespace-nowrap first:pl-4" aria-sort={sort?.field === k ? (sort.dir === "asc" ? "ascending" : "descending") : undefined}>
                      <button type="button" onClick={() => sortBy(k)} className="inline-flex items-center gap-1 hover:text-ink">
                        {labelOf(k)}
                        {sort?.field === k && (sort.dir === "asc" ? <ArrowUp className="size-3" aria-hidden /> : <ArrowDown className="size-3" aria-hidden />)}
                      </button>
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {d.data.map((r) => {
                  const fmt = formatRow(config.formatting, r);
                  return (
                    <tr
                      key={r.id}
                      className={cn("relative cursor-pointer border-b border-border last:border-0 hover:bg-surface-sunken/50", fmt.row && rowToneClass[fmt.row])}
                      onClick={(e) => {
                        if (!(e.target as HTMLElement).closest("a,button")) router.push(`/modules/record?id=${r.id}`);
                      }}
                    >
                      {shown.map((k, i) => (
                        <td key={k} className={cn("max-w-[280px] px-3 py-2.5 align-middle first:pl-4", i === 0 && "relative")}>
                          {fmt.cells[k] ? <span className={cn("inline-flex rounded px-1.5 py-0.5", toneClass[fmt.cells[k]])}>{cell(r, k)}</span> : cell(r, k)}
                          {i === 0 && !shown.includes("title") && (
                            <Link href={`/modules/record?id=${r.id}`} className="absolute inset-0" aria-label={r.title}>
                              <span className="sr-only">{r.title}</span>
                            </Link>
                          )}
                        </td>
                      ))}
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          {d.total > d.per_page && (
            <div className="border-t border-border">
              <Pager page={d.page} perPage={d.per_page} total={d.total} onPage={setPage} />
            </div>
          )}
        </Card>
      )}
      {d && <p className="mt-2 text-[12px] text-ink-subtle">{t("custom.record.count", { n: d.total })}</p>}

      <ViewDialog
        open={customising}
        config={{ ...config, columns: shown }}
        fields={fields}
        members={members}
        onClose={() => setCustomising(false)}
        onApply={(c) => {
          setConfig(c);
          setPage(1);
        }}
      />
      <SaveViewDialog
        open={saving}
        canShare={!!views.data?.can_share}
        onClose={() => setSaving(false)}
        onSave={async (name, shared) => {
          const v = await api<SavedView>(`/api/v1/custom/modules/${m.id}/views`, { method: "POST", body: { name, is_shared: shared, config } });
          await views.reload();
          setViewId(v.id);
        }}
      />
      <ConfirmDialog
        open={!!deletingView}
        onClose={() => setDeletingView(null)}
        onConfirm={async () => {
          if (!deletingView) return;
          try {
            await api(`/api/v1/custom/views/${deletingView.id}`, { method: "DELETE" });
            views.setData((p) => p && { ...p, data: p.data.filter((x) => x.id !== deletingView.id) });
            choose(null);
          } catch (e) {
            setError(actionError(e, t("custom.error")));
          }
          setDeletingView(null);
        }}
        title={t("custom.view.delete", { name: deletingView?.name ?? "" })}
        description={deletingView?.is_shared ? t("custom.view.deleteSharedHint") : t("custom.view.deleteHint")}
        confirmLabel={t("custom.view.deleteButton")}
      />
      <RecordSheet open={creating} module={m} members={members} onClose={() => setCreating(false)} onSaved={(r) => router.push(`/modules/record?id=${r.record.id}`)} />
    </>
  );
}

function SaveViewDialog({ open, canShare, onClose, onSave }: { open: boolean; canShare: boolean; onClose: () => void; onSave: (name: string, shared: boolean) => Promise<void> }) {
  const { t } = useI18n();
  const [name, setName] = useState("");
  const [shared, setShared] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (open) {
      setName("");
      setShared(false);
      setErrors({ fields: {} });
    }
  }, [open]);
  const save = async (e?: React.FormEvent) => {
    e?.preventDefault();
    setBusy(true);
    try {
      await onSave(name, shared);
      onClose();
    } catch (er) {
      setErrors(toFormErrors(er));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("custom.view.saveAs")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => void save()} loading={busy}>
            {t("custom.view.saveButton")}
          </Button>
        </>
      }
    >
      <form onSubmit={save} noValidate className="space-y-4">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <Field label={t("custom.view.name")} htmlFor="sv-name" error={fieldMessage(t("custom.view.name"), errors.fields.name ?? errors.fields.config)}>
          <Input id="sv-name" autoFocus value={name} maxLength={60} onChange={(e) => setName(e.target.value)} invalid={!!errors.fields.name} />
        </Field>
        {canShare && (
          <label className="flex items-start gap-2.5 text-[13.5px]">
            <input type="checkbox" className="mt-0.5 size-4 accent-[var(--accent)]" checked={shared} onChange={(e) => setShared(e.target.checked)} />
            <span>
              {t("custom.view.share")}
              <span className="block text-[12px] text-ink-subtle">{t("custom.view.shareHint")}</span>
            </span>
          </label>
        )}
      </form>
    </Dialog>
  );
}
