"use client";

import { useCallback, useState, type FormEvent } from "react";
import Link from "next/link";
import { Check, Filter, Pencil, Plus, Tags, Trash2, X } from "lucide-react";

import { useMembers, useSources, useTagSuggestions } from "@/components/crm/hooks";
import { TagInput } from "@/components/crm/tag-input";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { LeadSource, Member, Segment, SegmentCriteria } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { compactCriteria } from "@/lib/crm";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { formatDate } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const COLORS = ["#0F6E5F", "#D9731A", "#3F5BA9", "#8A4FA3", "#2F7D32", "#A8493B", "#2D7F94", "#6B6B2F"];

function SourcesCard() {
  const { t } = useI18n();
  const { api, can } = useCompany();
  const sources = useSources();
  const manage = can("crm.sources.manage");
  const [name, setName] = useState("");
  const [editing, setEditing] = useState<{ id: string; name: string } | null>(null);
  const [deleting, setDeleting] = useState<LeadSource | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setErr(undefined);
    try {
      await fn();
      await sources.reload();
    } catch (e) {
      const f = toFormErrors(e);
      setErr(f.form ?? (f.fields.name && fieldMessage(t("org.field.name"), f.fields.name)));
    } finally {
      setBusy(false);
    }
  };
  const add = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return;
    void run(async () => {
      await api("/api/v1/lead-sources", { method: "POST", body: { name } });
      setName("");
    });
  };
  const save = (s: LeadSource, patch: { name?: string; is_active?: boolean }) =>
    run(async () => {
      await api(`/api/v1/lead-sources/${s.id}`, { method: "PATCH", body: { name: patch.name ?? s.name, is_active: patch.is_active ?? s.is_active } });
      setEditing(null);
    });

  return (
    <Card className="overflow-hidden">
      <div className="border-b border-border px-5 py-4">
        <h2 className="text-[15px] font-semibold">{t("crm.sources.title")}</h2>
        <p className="mt-0.5 text-[13px] text-ink-muted">{t("crm.sources.subtitle")}</p>
      </div>
      {err && (
        <div className="px-5 pt-4">
          <Alert tone="danger">{err}</Alert>
        </div>
      )}
      {sources.loading && !sources.data ? (
        <SkeletonRows rows={3} />
      ) : (
        <ul className="divide-y divide-border">
          {(sources.data ?? []).map((s) => (
            <li key={s.id} className="group flex items-center gap-3 px-5 py-2.5">
              {editing?.id === s.id ? (
                <form
                  className="flex flex-1 items-center gap-2"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void save(s, { name: editing.name });
                  }}
                >
                  <Input value={editing.name} onChange={(e) => setEditing({ ...editing, name: e.target.value })} aria-label={t("org.field.name")} className="h-8" autoFocus />
                  <Button type="submit" variant="ghost" size="icon" loading={busy} aria-label={t("common.save")}>
                    <Check className="size-4" />
                  </Button>
                  <Button type="button" variant="ghost" size="icon" onClick={() => setEditing(null)} aria-label={t("common.cancel")}>
                    <X className="size-4" />
                  </Button>
                </form>
              ) : (
                <>
                  <span className={cn("flex-1 text-[13.5px]", !s.is_active && "text-ink-subtle line-through")}>{s.name}</span>
                  <span className="font-mono text-[12px] text-ink-subtle tabular-nums">{s.lead_count === 1 ? t("crm.sources.leadsOne") : t("crm.sources.leads", { count: s.lead_count })}</span>
                  {manage && (
                    <>
                      <label className="flex items-center gap-1.5 text-[12.5px] text-ink-muted">
                        <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={s.is_active} disabled={busy} onChange={(e) => void save(s, { is_active: e.target.checked })} />
                        {t("crm.sources.active")}
                      </label>
                      <Button variant="ghost" size="icon" onClick={() => setEditing({ id: s.id, name: s.name })} aria-label={t("common.editItem", { name: s.name })}>
                        <Pencil className="size-4" />
                      </Button>
                      <Button variant="ghost" size="icon" disabled={s.lead_count > 0} title={s.lead_count > 0 ? t("crm.sources.inUse") : undefined} onClick={() => setDeleting(s)} aria-label={t("common.deleteItem", { name: s.name })}>
                        <Trash2 className="size-4" />
                      </Button>
                    </>
                  )}
                </>
              )}
            </li>
          ))}
        </ul>
      )}
      {manage && (
        <form onSubmit={add} className="flex gap-2 border-t border-border bg-surface-sunken/40 px-5 py-3">
          <Input value={name} onChange={(e) => setName(e.target.value)} placeholder={t("crm.sources.new")} aria-label={t("crm.sources.new")} maxLength={80} />
          <Button type="submit" variant="secondary" loading={busy && !editing && !deleting} disabled={!name.trim()}>
            <Plus className="size-4" aria-hidden />
            {t("crm.sources.add")}
          </Button>
        </form>
      )}
      <ConfirmDialog
        open={!!deleting}
        onClose={() => setDeleting(null)}
        onConfirm={() =>
          void run(async () => {
            if (deleting) await api(`/api/v1/lead-sources/${deleting.id}`, { method: "DELETE" });
            setDeleting(null);
          })
        }
        title={t("common.deleteItem", { name: deleting?.name ?? "" })}
        description={t("crm.sources.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={busy}
      />
    </Card>
  );
}

function criteriaChips(c: SegmentCriteria, t: ReturnType<typeof useI18n>["t"], sources: LeadSource[], members: Member[], locale: ReturnType<typeof useI18n>["locale"]): string[] {
  const out: string[] = [];
  if (c.kind) out.push(t(`crm.kind.${c.kind}`));
  if (c.status) out.push(t(`crm.customer.${c.status}`));
  if (c.tags_any?.length) out.push(t("crm.segment.anyOf", { tags: c.tags_any.join(", ") }));
  if (c.tags_all?.length) out.push(t("crm.segment.allOf", { tags: c.tags_all.join(", ") }));
  if (c.source_id) out.push(sources.find((s) => s.id === c.source_id)?.name ?? t("crm.field.source"));
  if (c.owner_user_id) {
    const m = members.find((x) => x.user_id === c.owner_user_id);
    out.push(t("crm.segment.ownedBy", { name: m ? m.display_name || m.full_name : "—" }));
  }
  if (c.city) out.push(t("crm.segment.inCity", { city: c.city }));
  if (c.created_after) out.push(t("crm.segment.since", { date: formatDate(locale, c.created_after) }));
  if (c.inactive_days) out.push(t("crm.segment.quiet", { count: c.inactive_days }));
  return out;
}

function SegmentDialog({
  open,
  value,
  onClose,
  onSaved,
  sources,
  members,
  suggestions,
}: {
  open: boolean;
  value: Segment | null;
  onClose: () => void;
  onSaved: () => void;
  sources: LeadSource[];
  members: Member[];
  suggestions: string[];
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [color, setColor] = useState(COLORS[0]!);
  const [c, setC] = useState<SegmentCriteria>({});
  const [key, setKey] = useState<string>();
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const k = open ? (value?.id ?? "new") : undefined;
  if (k !== key) {
    setKey(k);
    setErrors({ fields: {} });
    setName(value?.name ?? "");
    setDescription(value?.description ?? "");
    setColor(value?.color ?? COLORS[0]!);
    setC(value?.criteria ?? {});
  }
  const set = <F extends keyof SegmentCriteria>(f: F, v: SegmentCriteria[F]) => setC((x) => ({ ...x, [f]: v }));
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    const body = { name, description, color, criteria: compactCriteria(c), version: value?.version };
    try {
      if (value) await api(`/api/v1/segments/${value.id}`, { method: "PATCH", body });
      else await api("/api/v1/segments", { method: "POST", body });
      onSaved();
      onClose();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };
  const criteriaError = Object.entries(errors.fields).find(([f]) => f.startsWith("criteria"))?.[1];
  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={value ? t("crm.segment.edit") : t("crm.segment.new")}
      description={t("crm.segment.hint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="segment-form" variant="primary" loading={busy}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <form id="segment-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("org.field.name")} htmlFor="g-name" className="sm:col-span-2" error={fieldMessage(t("org.field.name"), errors.fields.name)}>
          <Input id="g-name" value={name} onChange={(e) => setName(e.target.value)} autoFocus maxLength={80} />
        </Field>
        <Field label={t("crm.field.description")} htmlFor="g-desc" className="sm:col-span-2">
          <Input id="g-desc" value={description} onChange={(e) => setDescription(e.target.value)} maxLength={300} />
        </Field>
        <fieldset className="sm:col-span-2">
          <legend className="mb-1.5 text-[13px] font-medium">{t("crm.segment.color")}</legend>
          <div className="flex gap-2">
            {COLORS.map((x) => (
              <button
                key={x}
                type="button"
                aria-pressed={color === x}
                aria-label={x}
                onClick={() => setColor(x)}
                className={cn("size-7 rounded-full ring-offset-2 ring-offset-surface-raised", color === x && "ring-2 ring-ink")}
                style={{ background: x }}
              />
            ))}
          </div>
        </fieldset>
        <h3 className="border-t border-border pt-4 text-[13px] font-semibold sm:col-span-2">{t("crm.segment.conditions")}</h3>
        {criteriaError && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{criteriaError}</Alert>
          </div>
        )}
        <Field label={t("crm.field.kind")} htmlFor="g-kind">
          <Select id="g-kind" value={c.kind ?? ""} onChange={(e) => set("kind", (e.target.value || undefined) as SegmentCriteria["kind"])}>
            <option value="">{t("crm.filter.anyKind")}</option>
            <option value="business">{t("crm.kind.business")}</option>
            <option value="individual">{t("crm.kind.individual")}</option>
          </Select>
        </Field>
        <Field label={t("crm.field.status")} htmlFor="g-status">
          <Select id="g-status" value={c.status ?? ""} onChange={(e) => set("status", (e.target.value || undefined) as SegmentCriteria["status"])}>
            <option value="">{t("crm.filter.all")}</option>
            <option value="active">{t("crm.customer.active")}</option>
            <option value="inactive">{t("crm.customer.inactive")}</option>
          </Select>
        </Field>
        <Field label={t("crm.segment.tagsAny")} htmlFor="g-any" className="sm:col-span-2">
          <TagInput id="g-any" value={c.tags_any ?? []} onChange={(v) => set("tags_any", v)} suggestions={suggestions} />
        </Field>
        <Field label={t("crm.segment.tagsAll")} htmlFor="g-all" className="sm:col-span-2">
          <TagInput id="g-all" value={c.tags_all ?? []} onChange={(v) => set("tags_all", v)} suggestions={suggestions} />
        </Field>
        <Field label={t("crm.field.source")} htmlFor="g-source">
          <Select id="g-source" value={c.source_id ?? ""} onChange={(e) => set("source_id", e.target.value || undefined)}>
            <option value="">{t("crm.filter.anySource")}</option>
            {sources.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </Select>
        </Field>
        <Field label={t("crm.field.owner")} htmlFor="g-owner">
          <Select id="g-owner" value={c.owner_user_id ?? ""} onChange={(e) => set("owner_user_id", e.target.value || undefined)}>
            <option value="">{t("crm.filter.anyone")}</option>
            {members.map((m) => (
              <option key={m.user_id} value={m.user_id}>
                {m.display_name || m.full_name}
              </option>
            ))}
          </Select>
        </Field>
        <Field label={t("address.city")} htmlFor="g-city">
          <Input id="g-city" value={c.city ?? ""} onChange={(e) => set("city", e.target.value)} />
        </Field>
        <Field label={t("crm.segment.createdAfter")} htmlFor="g-after">
          <Input id="g-after" type="date" value={c.created_after ?? ""} onChange={(e) => set("created_after", e.target.value || undefined)} />
        </Field>
        <Field label={t("crm.segment.inactiveDays")} htmlFor="g-quiet" hint={t("crm.segment.inactiveHint")} className="sm:col-span-2">
          <Input id="g-quiet" type="number" min={1} max={3650} value={c.inactive_days ?? ""} onChange={(e) => set("inactive_days", e.target.value ? Number(e.target.value) : undefined)} className="sm:w-40" />
        </Field>
      </form>
    </Dialog>
  );
}

function SegmentsCard() {
  const { t, locale } = useI18n();
  const { api, active, can } = useCompany();
  const manage = can("crm.segments.manage");
  const fetcher = useCallback(() => api<Segment[]>("/api/v1/segments"), [api]);
  const segments = useResource(active && can("crm.customers.view") ? fetcher : null);
  const sources = useSources();
  const { members } = useMembers();
  const suggestions = useTagSuggestions();
  const [edit, setEdit] = useState<{ value: Segment | null } | null>(null);
  const [deleting, setDeleting] = useState<Segment | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();

  const remove = async () => {
    if (!deleting) return;
    setBusy(true);
    setErr(undefined);
    try {
      await api(`/api/v1/segments/${deleting.id}`, { method: "DELETE" });
      setDeleting(null);
      await segments.reload();
    } catch (e) {
      setErr(toFormErrors(e).form);
    } finally {
      setBusy(false);
    }
  };

  if (!can("crm.customers.view")) return null;
  return (
    <Card className="overflow-hidden">
      <div className="flex items-start justify-between gap-3 border-b border-border px-5 py-4">
        <div>
          <h2 className="text-[15px] font-semibold">{t("crm.segments.title")}</h2>
          <p className="mt-0.5 text-[13px] text-ink-muted">{t("crm.segments.subtitle")}</p>
        </div>
        {manage && (
          <Button variant="secondary" size="sm" onClick={() => setEdit({ value: null })}>
            <Plus className="size-4" aria-hidden />
            {t("crm.segment.new")}
          </Button>
        )}
      </div>
      {segments.error ? (
        <div className="p-5">
          <Alert tone="danger">{toFormErrors(segments.error).form}</Alert>
        </div>
      ) : segments.loading && !segments.data ? (
        <SkeletonRows rows={2} />
      ) : !segments.data?.length ? (
        <EmptyState icon={Filter} title={t("crm.segments.empty")} description={t("crm.segments.emptyHint")} />
      ) : (
        <ul className="divide-y divide-border">
          {segments.data.map((s) => (
            <li key={s.id} className="group flex items-start gap-3 px-5 py-3.5">
              <span className="mt-1.5 size-2.5 shrink-0 rounded-full" style={{ background: s.color }} aria-hidden />
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2">
                  <Link href={`/crm/customers?segment=${s.id}`} className="text-[14px] font-medium hover:underline">
                    {s.name}
                  </Link>
                  <span className="font-mono text-[12px] text-ink-subtle tabular-nums">{s.customer_count === 1 ? t("crm.segments.countOne") : t("crm.segments.count", { count: s.customer_count })}</span>
                </div>
                {s.description && <p className="text-[12.5px] text-ink-muted">{s.description}</p>}
                <div className="mt-1.5 flex flex-wrap gap-1">
                  {criteriaChips(s.criteria, t, sources.data ?? [], members, locale).map((chip) => (
                    <Badge key={chip}>{chip}</Badge>
                  ))}
                </div>
              </div>
              {manage && (
                <div className="flex opacity-100 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100">
                  <Button variant="ghost" size="icon" onClick={() => setEdit({ value: s })} aria-label={t("common.editItem", { name: s.name })}>
                    <Pencil className="size-4" />
                  </Button>
                  <Button variant="ghost" size="icon" onClick={() => setDeleting(s)} aria-label={t("common.deleteItem", { name: s.name })}>
                    <Trash2 className="size-4" />
                  </Button>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
      <SegmentDialog
        open={!!edit}
        value={edit?.value ?? null}
        onClose={() => setEdit(null)}
        onSaved={() => void segments.reload()}
        sources={sources.data ?? []}
        members={members}
        suggestions={suggestions}
      />
      <ConfirmDialog
        open={!!deleting}
        onClose={() => setDeleting(null)}
        onConfirm={() => void remove()}
        title={t("common.deleteItem", { name: deleting?.name ?? "" })}
        description={t("crm.segments.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={busy}
        error={err}
      />
    </Card>
  );
}

export default function CrmSettingsPage() {
  const { t } = useI18n();
  return (
    <>
      <PageHeader eyebrow={t("nav.section.crm")} title={t("nav.crmSettings")} description={t("crm.settings.subtitle")} />
      <div className="grid gap-5 xl:grid-cols-[minmax(0,1fr)_minmax(0,1.4fr)]">
        <SourcesCard />
        <SegmentsCard />
      </div>
      <p className="mt-4 flex items-center gap-1.5 text-[12.5px] text-ink-subtle">
        <Tags className="size-3.5" aria-hidden />
        {t("crm.settings.tagsNote")}
      </p>
    </>
  );
}
