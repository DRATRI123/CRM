"use client";

import { useCallback, useMemo, useState, type FormEvent } from "react";
import { Building2, MapPin, Pencil, Plus, Trash2 } from "lucide-react";

import { AddressFields, formatAddress } from "@/components/org/address-fields";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Address, Branch } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { timeZones } from "@/lib/org";
import { useResource } from "@/lib/use-resource";

type Form = {
  name: string;
  code: string;
  email: string;
  phone: string;
  timezone: string;
  address: Address;
  status: "active" | "inactive";
  is_headquarters: boolean;
};

const blank: Form = { name: "", code: "", email: "", phone: "", timezone: "", address: {}, status: "active", is_headquarters: false };

function BranchSheet({ branch, open, onClose, onSaved }: { branch: Branch | null; open: boolean; onClose: () => void; onSaved: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const zones = useMemo(timeZones, []);
  const [form, setForm] = useState<Form>(blank);
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [loadedFor, setLoadedFor] = useState<string | null | undefined>(undefined);

  // Reset the form whenever the sheet opens for a different branch.
  const key = open ? (branch?.id ?? "new") : undefined;
  if (key !== loadedFor) {
    setLoadedFor(key);
    setErrors({ fields: {} });
    setForm(
      branch
        ? {
            name: branch.name,
            code: branch.code,
            email: branch.email ?? "",
            phone: branch.phone ?? "",
            timezone: branch.timezone ?? "",
            address: branch.address,
            status: branch.status,
            is_headquarters: branch.is_headquarters,
          }
        : blank,
    );
  }

  const set = (k: keyof Form) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) =>
    setForm((f) => ({ ...f, [k]: e.target.value }));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      if (branch) await api(`/api/v1/branches/${branch.id}`, { method: "PATCH", body: { ...form, version: branch.version } });
      else await api("/api/v1/branches", { method: "POST", body: form });
      onSaved();
      onClose();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  const f = (k: string, label: string) => fieldMessage(label, errors.fields[k]);
  return (
    <Dialog
      side
      open={open}
      onClose={onClose}
      title={branch ? t("branches.edit") : t("branches.add")}
      description={t("branches.formHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="branch-form" variant="primary" loading={busy}>
            {branch ? t("common.save") : t("branches.add")}
          </Button>
        </>
      }
    >
      <form id="branch-form" onSubmit={submit} noValidate className="flex flex-col gap-6">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <div className="grid gap-4 sm:grid-cols-[1fr_140px]">
          <Field label={t("org.field.name")} htmlFor="b-name" error={f("name", t("org.field.name"))}>
            <Input id="b-name" value={form.name} onChange={set("name")} invalid={!!errors.fields.name} autoFocus />
          </Field>
          <Field label={t("org.field.code")} htmlFor="b-code" error={f("code", t("org.field.code"))}>
            <Input id="b-code" value={form.code} onChange={(e) => setForm((x) => ({ ...x, code: e.target.value.toUpperCase() }))} invalid={!!errors.fields.code} className="font-mono" placeholder="AHM" />
          </Field>
          <Field label={t("field.email")} htmlFor="b-email" error={f("email", t("field.email"))}>
            <Input id="b-email" type="email" value={form.email} onChange={set("email")} invalid={!!errors.fields.email} />
          </Field>
          <Field label={t("field.phone")} htmlFor="b-phone" error={f("phone", t("field.phone"))}>
            <Input id="b-phone" type="tel" value={form.phone} onChange={set("phone")} />
          </Field>
          <Field label={t("field.timezone")} htmlFor="b-tz" className="sm:col-span-2" error={f("timezone", t("field.timezone"))}>
            <Select id="b-tz" value={form.timezone} onChange={set("timezone")}>
              <option value="">{t("branches.companyTimezone")}</option>
              {zones.map((z) => (
                <option key={z} value={z}>
                  {z.replaceAll("_", " ")}
                </option>
              ))}
            </Select>
          </Field>
          {branch && (
            <Field label={t("org.field.status")} htmlFor="b-status" error={f("status", t("org.field.status"))}>
              <Select id="b-status" value={form.status} onChange={set("status")} disabled={branch.is_headquarters}>
                <option value="active">{t("status.active")}</option>
                <option value="inactive">{t("status.inactive")}</option>
              </Select>
            </Field>
          )}
        </div>
        <AddressFields idPrefix="b" value={form.address} onChange={(address) => setForm((x) => ({ ...x, address }))} />
        <label className="flex items-start gap-3 rounded-lg border border-border bg-surface p-3.5 text-[13px]">
          <input
            type="checkbox"
            className="mt-0.5 size-4 accent-[var(--accent)]"
            checked={form.is_headquarters}
            disabled={branch?.is_headquarters}
            onChange={(e) => setForm((x) => ({ ...x, is_headquarters: e.target.checked }))}
          />
          <span>
            <span className="block font-medium">{t("branches.headquarters")}</span>
            <span className="text-ink-muted">{branch?.is_headquarters ? t("branches.hqLocked") : t("branches.hqHint")}</span>
          </span>
        </label>
      </form>
    </Dialog>
  );
}

export default function BranchesPage() {
  const { t } = useI18n();
  const { api, can, active } = useCompany();
  const fetcher = useCallback(() => api<Branch[]>("/api/v1/branches"), [api]);
  const { data, loading, error, reload } = useResource(active ? fetcher : null);
  const [editing, setEditing] = useState<Branch | null>(null);
  const [sheetOpen, setSheetOpen] = useState(false);
  const [deleting, setDeleting] = useState<Branch | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<string>();

  const canCreate = can("company.branches.create");
  const canEdit = can("company.branches.edit");
  const canDelete = can("company.branches.delete");

  const openSheet = (b: Branch | null) => {
    setEditing(b);
    setSheetOpen(true);
  };

  const confirmDelete = async () => {
    if (!deleting) return;
    setDeleteBusy(true);
    setDeleteError(undefined);
    try {
      await api(`/api/v1/branches/${deleting.id}`, { method: "DELETE" });
      setDeleting(null);
      await reload();
    } catch (e) {
      setDeleteError(toFormErrors(e).form);
    } finally {
      setDeleteBusy(false);
    }
  };

  return (
    <>
      <PageHeader
        title={t("nav.branches")}
        description={t("branches.subtitle")}
        actions={
          canCreate && (
            <Button variant="primary" onClick={() => openSheet(null)}>
              <Plus className="size-4" aria-hidden />
              {t("branches.add")}
            </Button>
          )
        }
      />
      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : loading && !data ? (
        <Card>
          <SkeletonRows rows={3} />
        </Card>
      ) : !data?.length ? (
        <Card>
          <EmptyState icon={Building2} title={t("branches.empty")} description={t("branches.emptyHint")} />
        </Card>
      ) : (
        <div className="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
          {data.map((b) => (
            <Card key={b.id} className="group flex flex-col p-5">
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <h2 className="truncate text-[15px] font-semibold">{b.name}</h2>
                    {b.is_headquarters && <Badge tone="saffron">{t("branches.hq")}</Badge>}
                    {b.status === "inactive" && <Badge>{t("status.inactive")}</Badge>}
                  </div>
                  <div className="mt-0.5 font-mono text-[12px] text-ink-subtle">{b.code}</div>
                </div>
                <div className="-mt-1 -mr-2 flex opacity-100 transition-opacity sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100">
                  {canEdit && (
                    <Button variant="ghost" size="icon" onClick={() => openSheet(b)} aria-label={t("common.editItem", { name: b.name })}>
                      <Pencil className="size-4" />
                    </Button>
                  )}
                  {canDelete && !b.is_headquarters && (
                    <Button variant="ghost" size="icon" onClick={() => setDeleting(b)} aria-label={t("common.deleteItem", { name: b.name })}>
                      <Trash2 className="size-4" />
                    </Button>
                  )}
                </div>
              </div>
              <div className="mt-3 flex min-h-5 items-center gap-1.5 text-[13px] text-ink-muted">
                {formatAddress(b.address) && (
                  <>
                    <MapPin className="size-3.5 shrink-0" aria-hidden />
                    <span className="truncate">{formatAddress(b.address)}</span>
                  </>
                )}
              </div>
              <dl className="mt-5 grid grid-cols-2 gap-3 border-t border-border pt-4">
                <div>
                  <dt className="text-[11px] tracking-wide text-ink-subtle uppercase">{t("branches.members")}</dt>
                  <dd className="mt-0.5 font-mono text-[18px] font-medium tabular-nums">{b.member_count}</dd>
                </div>
                <div>
                  <dt className="text-[11px] tracking-wide text-ink-subtle uppercase">{t("nav.departments")}</dt>
                  <dd className="mt-0.5 font-mono text-[18px] font-medium tabular-nums">{b.department_count}</dd>
                </div>
              </dl>
            </Card>
          ))}
        </div>
      )}
      <BranchSheet branch={editing} open={sheetOpen} onClose={() => setSheetOpen(false)} onSaved={() => void reload()} />
      <ConfirmDialog
        open={!!deleting}
        onClose={() => {
          setDeleting(null);
          setDeleteError(undefined);
        }}
        onConfirm={() => void confirmDelete()}
        title={t("branches.deleteTitle", { name: deleting?.name ?? "" })}
        description={t("branches.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={deleteBusy}
        error={deleteError}
      />
    </>
  );
}
