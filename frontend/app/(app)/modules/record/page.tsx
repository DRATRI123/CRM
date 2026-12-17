"use client";

import { Suspense, useCallback, useMemo, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, Pencil, Trash2, Waypoints } from "lucide-react";

import { useMembers } from "@/components/crm/hooks";
import { OwnerSelect } from "@/components/crm/owner-select";
import { FieldValue } from "@/components/custom/field-value";
import { ModuleIcon } from "@/components/custom/module-icon";
import { buildPatch, labelsFrom, RecordForm, toFormValues, type Labels } from "@/components/custom/record-form";
import { MemberAvatar } from "@/components/org/member-avatar";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { SkeletonRows } from "@/components/ui/page";
import type { RecordData, RecordDetail } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { isVisible } from "@/lib/custom";
import { actionError, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

export default function RecordPage() {
  return (
    <Suspense>
      <RecordView />
    </Suspense>
  );
}

function RecordView() {
  const { t } = useI18n();
  const id = useSearchParams().get("id") ?? "";
  const { api, active, can } = useCompany();
  const allowed = can("custom.records.view");
  const fetcher = useCallback(() => api<RecordDetail>(`/api/v1/custom/records/${encodeURIComponent(id)}`), [api, id]);
  const res = useResource(active && allowed && id ? fetcher : null);
  if (!allowed) return <Alert tone="info">{t("custom.noAccess")}</Alert>;
  if (res.error) return <Alert tone="danger">{toFormErrors(res.error).form}</Alert>;
  if (!res.data)
    return (
      <Card>
        <SkeletonRows rows={6} />
      </Card>
    );
  return <Detail d={res.data} onChange={(d) => res.setData(() => d)} />;
}

function Detail({ d, onChange }: { d: RecordDetail; onChange: (d: RecordDetail) => void }) {
  const { t, formatDateTime, formatRelative } = useI18n();
  const router = useRouter();
  const { api } = useCompany();
  const { members } = useMembers();
  const { record: r, module: m } = d;
  const fields = useMemo(() => m.fields.filter((f) => !f.archived_at), [m.fields]);
  const [editing, setEditing] = useState(false);
  const [values, setValues] = useState<RecordData>({});
  const [labels, setLabels] = useState<Labels>({});
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string>();

  const startEdit = () => {
    setValues(toFormValues(fields, r.data));
    setLabels(labelsFrom(d.refs));
    setErrors({ fields: {} });
    setEditing(true);
  };
  const save = async (e?: React.FormEvent) => {
    e?.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const patch = buildPatch(fields, values, toFormValues(fields, r.data));
      onChange(await api<RecordDetail>(`/api/v1/custom/records/${r.id}`, { method: "PATCH", body: { version: r.version, data: patch } }));
      setEditing(false);
    } catch (er) {
      setErrors(toFormErrors(er));
    } finally {
      setBusy(false);
    }
  };
  const changeOwner = async (owner: string) => {
    setError(undefined);
    try {
      onChange(await api<RecordDetail>(`/api/v1/custom/records/${r.id}`, { method: "PATCH", body: { version: r.version, owner_user_id: owner } }));
    } catch (e) {
      setError(actionError(e, t("custom.error")));
    }
  };
  const remove = async () => {
    setBusy(true);
    try {
      await api(`/api/v1/custom/records/${r.id}`, { method: "DELETE" });
      router.push(`/modules/records?m=${m.key}`);
    } catch (e) {
      setError(actionError(e, t("custom.error")));
      setDeleting(false);
    } finally {
      setBusy(false);
    }
  };

  const sections = (() => {
    const placed = new Set(m.layout.flatMap((s) => s.fields));
    const list = m.layout.map((s) => ({ ...s, fields: s.fields.filter((k) => fields.some((f) => f.key === k)) }));
    const extra = fields.filter((f) => !placed.has(f.key)).map((f) => f.key);
    if (extra.length) list.push({ title: null, columns: 2, fields: extra });
    return list.filter((s) => s.fields.length);
  })();

  return (
    <>
      <Link href={`/modules/records?m=${m.key}`} className="mb-3 inline-flex items-center gap-1 text-[13px] text-ink-muted hover:text-ink">
        <ArrowLeft className="size-3.5" aria-hidden />
        {m.plural_name}
      </Link>
      <header className="mb-6 flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex min-w-0 items-start gap-3">
          <ModuleIcon icon={m.icon} color={m.color} size="lg" />
          <div className="min-w-0">
            <p className="font-mono text-[12.5px] text-ink-subtle">{r.key}</p>
            <h1 className="text-[24px] font-semibold tracking-[-0.02em] break-words">{r.title}</h1>
            <p className="text-[12.5px] text-ink-muted">{t("custom.record.updated", { when: formatRelative(new Date(r.updated_at)) })}</p>
          </div>
        </div>
        {!editing && (
          <div className="flex shrink-0 gap-2">
            {r.can_edit && m.is_active && (
              <Button variant="primary" onClick={startEdit}>
                <Pencil className="size-4" aria-hidden />
                {t("custom.record.edit")}
              </Button>
            )}
            {r.can_delete && (
              <Button variant="ghost" size="icon" aria-label={t("custom.record.delete")} onClick={() => setDeleting(true)}>
                <Trash2 className="size-4" aria-hidden />
              </Button>
            )}
          </div>
        )}
      </header>
      {error && (
        <div className="mb-4">
          <Alert tone="danger">{error}</Alert>
        </div>
      )}
      <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_300px]">
        <Card className="p-5">
          {editing ? (
            <form onSubmit={save} noValidate className="space-y-5">
              {errors.form && <Alert tone="danger">{errors.form}</Alert>}
              <RecordForm
                module={m}
                values={values}
                onChange={(k, v) => setValues((p) => ({ ...p, [k]: v }))}
                errors={errors.fields}
                labels={labels}
                onLabel={(lid, l) => setLabels((p) => ({ ...p, [lid]: l }))}
                members={members}
                selfId={r.id}
                idPrefix="ed"
              />
              <div className="flex justify-end gap-2 border-t border-border pt-4">
                <Button variant="ghost" type="button" onClick={() => setEditing(false)}>
                  {t("common.cancel")}
                </Button>
                <Button variant="primary" type="submit" loading={busy}>
                  {t("common.save")}
                </Button>
              </div>
            </form>
          ) : fields.length === 0 ? (
            <p className="text-[13px] text-ink-muted">{t("custom.record.noFields")}</p>
          ) : (
            <div className="space-y-6">
              {sections.map((s, i) => (
                <section key={i}>
                  {s.title && <h2 className="mb-3 text-[12px] font-semibold tracking-wide text-ink-subtle uppercase">{s.title}</h2>}
                  <dl className={cn("grid gap-x-6 gap-y-4", s.columns === 2 && "sm:grid-cols-2")}>
                    {s.fields.map((k) => {
                      const f = fields.find((x) => x.key === k)!;
                      if (!isVisible(f, r.data)) return null;
                      const wide = s.columns === 2 && (f.field_type === "textarea" || f.field_type === "multi_select");
                      return (
                        <div key={k} className={cn("min-w-0", wide && "sm:col-span-2")}>
                          <dt className="mb-0.5 text-[12px] text-ink-subtle">{f.label}</dt>
                          <dd className="text-[14px] break-words">
                            <FieldValue field={f} value={r.data[k]} refs={d.refs} />
                          </dd>
                        </div>
                      );
                    })}
                  </dl>
                </section>
              ))}
            </div>
          )}
        </Card>
        <aside className="space-y-4">
          <Card className="p-4">
            <Field label={t("custom.col.owner")} htmlFor="rec-owner">
              {r.can_edit && m.is_active && members.length > 0 ? (
                <OwnerSelect id="rec-owner" value={r.owner_user_id ?? ""} onChange={(u) => void changeOwner(u)} members={members} />
              ) : (
                <div id="rec-owner" className="flex items-center gap-2 text-[13.5px]">
                  {r.owner_user_id && <MemberAvatar name={r.owner_name ?? "?"} seed={r.owner_user_id} size="sm" />}
                  {r.owner_name ?? "—"}
                </div>
              )}
            </Field>
            <dl className="mt-4 space-y-2 text-[12.5px]">
              <div className="flex justify-between gap-3">
                <dt className="text-ink-subtle">{t("custom.col.created")}</dt>
                <dd>{formatDateTime(new Date(r.created_at))}</dd>
              </div>
              <div className="flex justify-between gap-3">
                <dt className="text-ink-subtle">{t("custom.col.updated")}</dt>
                <dd>{formatDateTime(new Date(r.updated_at))}</dd>
              </div>
            </dl>
          </Card>
          {d.related.map((g) => (
            <Card key={`${g.module_key}.${g.field_key}`} className="p-4">
              <h2 className="mb-2 flex items-center gap-1.5 text-[13px] font-semibold">
                <Waypoints className="size-3.5 text-ink-subtle" aria-hidden />
                {g.module_name}
                <span className="font-normal text-ink-subtle">· {g.field_label}</span>
                <span className="ml-auto font-mono text-[11.5px] font-normal text-ink-subtle">{g.total}</span>
              </h2>
              <ul className="space-y-1">
                {g.items.map((it) => (
                  <li key={it.id}>
                    <Link href={`/modules/record?id=${it.id}`} className="flex items-center gap-2 rounded px-1.5 py-1 text-[13px] hover:bg-surface-sunken">
                      <span className="min-w-0 flex-1 truncate">{it.title}</span>
                      <span className="font-mono text-[11px] text-ink-subtle">{it.key}</span>
                    </Link>
                  </li>
                ))}
              </ul>
              {g.total > g.items.length && <p className="mt-1.5 text-[12px] text-ink-subtle">{t("custom.record.moreRelated", { n: g.total - g.items.length })}</p>}
            </Card>
          ))}
        </aside>
      </div>
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        onConfirm={() => void remove()}
        title={t("custom.record.deleteTitle", { key: r.key })}
        description={t("custom.record.deleteHint")}
        confirmLabel={t("custom.record.delete")}
        busy={busy}
      />
    </>
  );
}
