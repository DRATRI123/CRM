"use client";

import { Suspense, useCallback, useState, type FormEvent, type ReactNode } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, ArrowRightLeft, Building, Globe, Magnet, Mail, MapPin, Pencil, Phone, Plus, Power, Receipt, Star, Trash2, UserRound } from "lucide-react";

import { CustomFieldsCard } from "@/components/custom/entity-fields";
import { CustomerSheet } from "@/components/crm/customer-sheet";
import { useMembers, useSources, useTagSuggestions } from "@/components/crm/hooks";
import { OwnerSelect } from "@/components/crm/owner-select";
import { Timeline } from "@/components/crm/timeline";
import { AddressFields } from "@/components/org/address-fields";
import { RecordDocuments } from "@/components/documents/document-row";
import { RecordMessages } from "@/components/integrations/record-messages";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Address, AddressLabel, Contact, CustomerAddress, CustomerDetail } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const LABELS: AddressLabel[] = ["billing", "shipping", "office", "home", "other"];

function Row({ icon: Icon, label, children }: { icon?: typeof Mail; label: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[120px_1fr] gap-3 py-2 text-[13px]">
      <dt className="flex items-center gap-1.5 text-ink-subtle">
        {Icon && <Icon className="size-3.5" aria-hidden />}
        {label}
      </dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  );
}

function addressLine(a: Address): string {
  return [a.line1, a.line2, a.city, a.state, a.postal_code, a.country].filter(Boolean).join(", ");
}

function ContactDialog({
  customerId,
  value,
  open,
  onClose,
  onSaved,
}: {
  customerId: string;
  value: Contact | null;
  open: boolean;
  onClose: () => void;
  onSaved: (d: CustomerDetail) => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const empty = { full_name: "", title: "", email: "", phone: "", is_primary: false };
  const [form, setForm] = useState(empty);
  const [key, setKey] = useState<string>();
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const k = open ? (value?.id ?? "new") : undefined;
  if (k !== key) {
    setKey(k);
    setErrors({ fields: {} });
    setForm(value ? { full_name: value.full_name, title: value.title ?? "", email: value.email ?? "", phone: value.phone ?? "", is_primary: value.is_primary } : empty);
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const d = value
        ? await api<CustomerDetail>(`/api/v1/customers/${customerId}/contacts/${value.id}`, { method: "PATCH", body: { ...form, version: value.version } })
        : await api<CustomerDetail>(`/api/v1/customers/${customerId}/contacts`, { method: "POST", body: form });
      onSaved(d);
      onClose();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };
  const f = (key: string, label: string) => fieldMessage(label, errors.fields[key]);
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={value ? t("crm.contact.edit") : t("crm.contact.add")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="contact-form" variant="primary" loading={busy}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <form id="contact-form" onSubmit={submit} noValidate className="grid gap-4">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <Field label={t("crm.field.fullName")} htmlFor="k-name" error={f("full_name", t("crm.field.fullName"))}>
          <Input id="k-name" value={form.full_name} onChange={(e) => setForm((x) => ({ ...x, full_name: e.target.value }))} autoFocus />
        </Field>
        <Field label={t("crm.field.title")} htmlFor="k-title" error={f("title", t("crm.field.title"))}>
          <Input id="k-title" value={form.title} onChange={(e) => setForm((x) => ({ ...x, title: e.target.value }))} />
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("crm.field.email")} htmlFor="k-email" error={f("email", t("crm.field.email"))}>
            <Input id="k-email" type="email" value={form.email} onChange={(e) => setForm((x) => ({ ...x, email: e.target.value }))} />
          </Field>
          <Field label={t("crm.field.phone")} htmlFor="k-phone" error={f("phone", t("crm.field.phone"))}>
            <Input id="k-phone" type="tel" value={form.phone} onChange={(e) => setForm((x) => ({ ...x, phone: e.target.value }))} />
          </Field>
        </div>
        {!value?.is_primary && (
          <label className="flex items-center gap-2.5 text-[13px]">
            <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={form.is_primary} onChange={(e) => setForm((x) => ({ ...x, is_primary: e.target.checked }))} />
            {t("crm.contact.makePrimary")}
          </label>
        )}
      </form>
    </Dialog>
  );
}

function AddressDialog({
  customerId,
  value,
  open,
  onClose,
  onSaved,
}: {
  customerId: string;
  value: CustomerAddress | null;
  open: boolean;
  onClose: () => void;
  onSaved: (d: CustomerDetail) => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [label, setLabel] = useState<AddressLabel>("billing");
  const [address, setAddress] = useState<Address>({});
  const [isDefault, setIsDefault] = useState(false);
  const [key, setKey] = useState<string>();
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const k = open ? (value?.id ?? "new") : undefined;
  if (k !== key) {
    setKey(k);
    setErrors({ fields: {} });
    setLabel(value?.label ?? "billing");
    setAddress(value?.address ?? {});
    setIsDefault(value?.is_default ?? false);
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    const body = { label, address, is_default: isDefault };
    try {
      const d = value
        ? await api<CustomerDetail>(`/api/v1/customers/${customerId}/addresses/${value.id}`, { method: "PATCH", body: { ...body, version: value.version } })
        : await api<CustomerDetail>(`/api/v1/customers/${customerId}/addresses`, { method: "POST", body });
      onSaved(d);
      onClose();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={value ? t("crm.address.edit") : t("crm.address.add")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="address-form" variant="primary" loading={busy}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <form id="address-form" onSubmit={submit} noValidate className="grid gap-4">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        {errors.fields.address && <Alert tone="danger">{fieldMessage(t("address.title"), errors.fields.address)}</Alert>}
        <Field label={t("crm.address.label")} htmlFor="a-label">
          <Select id="a-label" value={label} onChange={(e) => setLabel(e.target.value as AddressLabel)}>
            {LABELS.map((l) => (
              <option key={l} value={l}>
                {t(`crm.address.${l}`)}
              </option>
            ))}
          </Select>
        </Field>
        <AddressFields idPrefix="a" value={address} onChange={setAddress} />
        {!value?.is_default && (
          <label className="flex items-center gap-2.5 text-[13px]">
            <input type="checkbox" className="size-4 accent-[var(--accent)]" checked={isDefault} onChange={(e) => setIsDefault(e.target.checked)} />
            {t("crm.address.makeDefault")}
          </label>
        )}
      </form>
    </Dialog>
  );
}

function CustomerView({ id }: { id: string }) {
  const { t, formatDateTime } = useI18n();
  const router = useRouter();
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<CustomerDetail>(`/api/v1/customers/${id}`), [api, id]);
  const { data: c, loading, error, reload, setData } = useResource(active ? fetcher : null);
  const sources = useSources();
  const { members, nameOf } = useMembers();
  const tags = useTagSuggestions();
  const [editing, setEditing] = useState(false);
  const [timelineVersion, setTimelineVersion] = useState(0);
  const [contact, setContact] = useState<{ value: Contact | null } | null>(null);
  const [address, setAddress] = useState<{ value: CustomerAddress | null } | null>(null);
  const [removing, setRemoving] = useState<{ kind: "contact" | "address" | "customer"; id: string; name: string } | null>(null);
  const [assigning, setAssigning] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();

  const act = async (fn: () => Promise<void>) => {
    setBusy(true);
    setErr(undefined);
    try {
      await fn();
    } catch (e) {
      setErr(toFormErrors(e).form ?? Object.values(toFormErrors(e).fields)[0]);
    } finally {
      setBusy(false);
    }
  };
  const toggleStatus = () =>
    act(async () => {
      if (!c) return;
      const d = await api<CustomerDetail>(`/api/v1/customers/${c.id}`, { method: "PATCH", body: { version: c.version, status: c.status === "active" ? "inactive" : "active" } });
      setData(() => d);
    });
  const remove = () =>
    act(async () => {
      if (!c || !removing) return;
      if (removing.kind === "customer") {
        await api(`/api/v1/customers/${c.id}`, { method: "DELETE" });
        router.push("/crm/customers");
        return;
      }
      const path = removing.kind === "contact" ? "contacts" : "addresses";
      const d = await api<CustomerDetail>(`/api/v1/customers/${c.id}/${path}/${removing.id}`, { method: "DELETE" });
      setData(() => d);
      setRemoving(null);
    });
  const assign = () =>
    act(async () => {
      if (!c || !assigning) return;
      const d = await api<CustomerDetail>(`/api/v1/customers/${c.id}/assign`, { method: "POST", body: { version: c.version, owner_user_id: assigning } });
      setAssigning(null);
      try {
        await api(`/api/v1/customers/${c.id}`);
        setData(() => d);
      } catch {
        router.push("/crm/customers");
      }
    });

  if (error) {
    return (
      <>
        <BackLink />
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      </>
    );
  }
  if (loading && !c) {
    return (
      <Card>
        <SkeletonRows rows={4} />
      </Card>
    );
  }
  if (!c) return null;
  const KindIcon = c.kind === "business" ? Building : UserRound;

  return (
    <>
      <BackLink />
      <PageHeader
        eyebrow={
          <span className="flex items-center gap-2">
            <KindIcon className="size-3.5" aria-hidden />
            {t(`crm.kind.${c.kind}`)}
            {c.status === "inactive" && <Badge>{t("crm.customer.inactive")}</Badge>}
          </span>
        }
        title={c.display_name}
        description={c.legal_name && c.legal_name !== c.display_name ? c.legal_name : undefined}
        actions={
          <>
            {c.can_edit && (
              <Button variant="secondary" onClick={() => setEditing(true)}>
                <Pencil className="size-4" aria-hidden />
                {t("common.edit")}
              </Button>
            )}
            {c.can_assign && (
              <Button variant="secondary" onClick={() => setAssigning(c.owner_user_id ?? "")} disabled={!members.length}>
                <ArrowRightLeft className="size-4" aria-hidden />
                {t("crm.assign.owner")}
              </Button>
            )}
            {c.can_edit && (
              <Button variant="ghost" onClick={() => void toggleStatus()} loading={busy && !removing && assigning === null}>
                <Power className="size-4" aria-hidden />
                {c.status === "active" ? t("crm.customer.deactivate") : t("crm.customer.activate")}
              </Button>
            )}
            {c.can_delete && (
              <Button variant="ghost" size="icon" onClick={() => setRemoving({ kind: "customer", id: c.id, name: c.display_name })} aria-label={t("crm.customer.delete")}>
                <Trash2 className="size-4" />
              </Button>
            )}
          </>
        }
      />
      {err && !removing && assigning === null && (
        <div className="mb-4">
          <Alert tone="danger">{err}</Alert>
        </div>
      )}
      <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.6fr)]">
        <div className="space-y-5">
          <Card className="p-5">
            <h2 className="mb-1 text-[13px] font-semibold">{t("crm.customer.details")}</h2>
            <dl className="divide-y divide-border">
              <Row icon={Mail} label={t("crm.field.email")}>
                {c.email ? <a href={`mailto:${c.email}`} className="text-accent hover:underline">{c.email}</a> : <span className="text-ink-subtle">—</span>}
              </Row>
              <Row icon={Phone} label={t("crm.field.phone")}>
                {c.phone ? <a href={`tel:${c.phone.replace(/\s/g, "")}`} className="font-mono text-accent hover:underline">{c.phone}</a> : <span className="text-ink-subtle">—</span>}
              </Row>
              {c.kind === "business" && (
                <>
                  <Row icon={Globe} label={t("crm.field.website")}>
                    {c.website ? (
                      <a href={c.website.startsWith("http") ? c.website : `https://${c.website}`} target="_blank" rel="noopener noreferrer" className="text-accent hover:underline">
                        {c.website}
                      </a>
                    ) : (
                      <span className="text-ink-subtle">—</span>
                    )}
                  </Row>
                  <Row icon={Receipt} label={t("crm.field.taxId")}>{c.tax_id ? <span className="font-mono">{c.tax_id}</span> : <span className="text-ink-subtle">—</span>}</Row>
                  <Row label={t("crm.field.industry")}>{c.industry ?? <span className="text-ink-subtle">—</span>}</Row>
                </>
              )}
              <Row label={t("crm.field.source")}>{c.source_name ?? <span className="text-ink-subtle">—</span>}</Row>
              <Row label={t("crm.field.owner")}>
                {c.owner_name ?? "—"}
                {c.branch_name && <span className="text-ink-subtle"> · {c.branch_name}</span>}
              </Row>
              <Row label={t("crm.field.tags")}>
                {c.tags.length ? (
                  <span className="flex flex-wrap gap-1">
                    {c.tags.map((x) => (
                      <Badge key={x}>{x}</Badge>
                    ))}
                  </span>
                ) : (
                  <span className="text-ink-subtle">—</span>
                )}
              </Row>
              <Row label={t("crm.field.created")}>{formatDateTime(new Date(c.created_at))}</Row>
            </dl>
            {c.leads.length > 0 && (
              <div className="mt-3 border-t border-border pt-3">
                <h3 className="mb-1.5 flex items-center gap-1.5 text-[12.5px] font-medium text-ink-muted">
                  <Magnet className="size-3.5" aria-hidden />
                  {t("crm.customer.fromLeads")}
                </h3>
                <ul className="space-y-1 text-[13px]">
                  {c.leads.map((l) => (
                    <li key={l.id}>
                      <Link href={`/crm/lead?id=${l.id}`} className="text-accent hover:underline">
                        {l.full_name}
                      </Link>
                      {l.converted_at && <span className="text-ink-subtle"> · {formatDateTime(new Date(l.converted_at))}</span>}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </Card>

          <CustomFieldsCard entity="customer" record={c} />
          <RecordDocuments recordType="customer" recordId={c.id} />
          <RecordMessages recordType="customer" recordId={c.id} onSent={() => setTimelineVersion((v) => v + 1)} />

          <Card className="overflow-hidden">
            <div className="flex items-center justify-between border-b border-border px-5 py-3">
              <h2 className="text-[13px] font-semibold">{t("crm.contact.title", { count: c.contacts.length })}</h2>
              {c.can_edit && (
                <Button variant="ghost" size="sm" onClick={() => setContact({ value: null })}>
                  <Plus className="size-4" aria-hidden />
                  {t("crm.contact.add")}
                </Button>
              )}
            </div>
            {c.contacts.length === 0 ? (
              <p className="px-5 py-6 text-center text-[13px] text-ink-subtle">{t("crm.contact.empty")}</p>
            ) : (
              <ul className="divide-y divide-border">
                {c.contacts.map((k) => (
                  <li key={k.id} className="group flex items-start gap-3 px-5 py-3">
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5 text-[13.5px] font-medium">
                        {k.full_name}
                        {k.is_primary && (
                          <Badge tone="accent">
                            <Star className="size-3" aria-hidden />
                            {t("crm.contact.primary")}
                          </Badge>
                        )}
                      </div>
                      {k.title && <div className="text-[12.5px] text-ink-muted">{k.title}</div>}
                      <div className="mt-0.5 flex flex-wrap gap-x-3 text-[12.5px]">
                        {k.email && <a href={`mailto:${k.email}`} className="text-accent hover:underline">{k.email}</a>}
                        {k.phone && <a href={`tel:${k.phone.replace(/\s/g, "")}`} className="font-mono text-accent hover:underline">{k.phone}</a>}
                      </div>
                    </div>
                    {c.can_edit && (
                      <div className="flex opacity-100 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100">
                        <Button variant="ghost" size="icon" onClick={() => setContact({ value: k })} aria-label={t("common.editItem", { name: k.full_name })}>
                          <Pencil className="size-4" />
                        </Button>
                        <Button variant="ghost" size="icon" onClick={() => setRemoving({ kind: "contact", id: k.id, name: k.full_name })} aria-label={t("common.deleteItem", { name: k.full_name })}>
                          <Trash2 className="size-4" />
                        </Button>
                      </div>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </Card>

          <Card className="overflow-hidden">
            <div className="flex items-center justify-between border-b border-border px-5 py-3">
              <h2 className="text-[13px] font-semibold">{t("crm.address.title")}</h2>
              {c.can_edit && (
                <Button variant="ghost" size="sm" onClick={() => setAddress({ value: null })}>
                  <Plus className="size-4" aria-hidden />
                  {t("crm.address.add")}
                </Button>
              )}
            </div>
            {c.addresses.length === 0 ? (
              <p className="px-5 py-6 text-center text-[13px] text-ink-subtle">{t("crm.address.empty")}</p>
            ) : (
              <ul className="divide-y divide-border">
                {c.addresses.map((a) => (
                  <li key={a.id} className="group flex items-start gap-3 px-5 py-3">
                    <MapPin className="mt-0.5 size-4 shrink-0 text-ink-subtle" aria-hidden />
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5 text-[12.5px] font-medium text-ink-muted">
                        {t(`crm.address.${a.label}`)}
                        {a.is_default && <Badge tone="accent">{t("crm.address.default")}</Badge>}
                      </div>
                      <div className="text-[13px] leading-5">{addressLine(a.address)}</div>
                    </div>
                    {c.can_edit && (
                      <div className="flex opacity-100 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100">
                        <Button variant="ghost" size="icon" onClick={() => setAddress({ value: a })} aria-label={t("crm.address.edit")}>
                          <Pencil className="size-4" />
                        </Button>
                        <Button variant="ghost" size="icon" onClick={() => setRemoving({ kind: "address", id: a.id, name: t(`crm.address.${a.label}`) })} aria-label={t("crm.address.delete")}>
                          <Trash2 className="size-4" />
                        </Button>
                      </div>
                    )}
                  </li>
                ))}
              </ul>
            )}
          </Card>
        </div>
        <Timeline customerId={c.id} version={timelineVersion} canLog nameOf={nameOf} onChanged={() => void reload()} />
      </div>

      <CustomerSheet open={editing} customer={c} onClose={() => setEditing(false)} onSaved={(d) => setData(() => d)} sources={sources.data ?? []} members={members} tagSuggestions={tags} />
      <ContactDialog customerId={c.id} open={!!contact} value={contact?.value ?? null} onClose={() => setContact(null)} onSaved={(d) => setData(() => d)} />
      <AddressDialog customerId={c.id} open={!!address} value={address?.value ?? null} onClose={() => setAddress(null)} onSaved={(d) => setData(() => d)} />
      <Dialog
        open={assigning !== null}
        onClose={() => setAssigning(null)}
        title={t("crm.assign.owner")}
        description={t("crm.assign.customerBody")}
        footer={
          <>
            <Button variant="ghost" onClick={() => setAssigning(null)}>
              {t("common.cancel")}
            </Button>
            <Button variant="primary" loading={busy} disabled={!assigning} onClick={() => void assign()}>
              {t("crm.assign.action")}
            </Button>
          </>
        }
      >
        <Field label={t("crm.field.owner")} htmlFor="c-assign">
          <OwnerSelect id="c-assign" value={assigning ?? ""} onChange={setAssigning} members={members} />
        </Field>
        {err && (
          <div className="mt-3">
            <Alert tone="danger">{err}</Alert>
          </div>
        )}
      </Dialog>
      <ConfirmDialog
        open={!!removing}
        onClose={() => setRemoving(null)}
        onConfirm={() => void remove()}
        title={t("crm.remove.title", { name: removing?.name ?? "" })}
        description={removing?.kind === "customer" ? t("crm.customer.deleteBody") : t("crm.remove.body")}
        confirmLabel={t("common.delete")}
        busy={busy}
        error={removing ? err : undefined}
      />
    </>
  );
}

function BackLink() {
  const { t } = useI18n();
  return (
    <Link href="/crm/customers" className="mb-3 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
      <ArrowLeft className="size-4" aria-hidden />
      {t("nav.customers")}
    </Link>
  );
}

function Inner() {
  const id = useSearchParams().get("id");
  const { t } = useI18n();
  if (!id) return <Alert tone="danger">{t("crm.missingId")}</Alert>;
  return <CustomerView id={id} />;
}

export default function CustomerPage() {
  return (
    <Suspense>
      <Inner />
    </Suspense>
  );
}
