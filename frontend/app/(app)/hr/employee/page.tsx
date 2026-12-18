"use client";

import { useSearchParams } from "next/navigation";
import { Suspense, useCallback, useState, type FormEvent } from "react";
import { Banknote, BriefcaseBusiness, HeartPulse, Lock, Plus, Trash2, UserRound } from "lucide-react";

import { AddressFields } from "@/components/org/address-fields";
import { MemberAvatar } from "@/components/org/member-avatar";
import { RecordDocuments } from "@/components/documents/document-row";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Address, Compensation, EmergencyContact, EmployeeProfile, EmploymentType, Shift } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { formatDate, formatMoney, isoDate } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const EMPLOYMENT: EmploymentType[] = ["full_time", "part_time", "contract", "intern"];

function Section({ icon: Icon, title, hint, children, aside }: { icon: typeof UserRound; title: string; hint?: string; children: React.ReactNode; aside?: React.ReactNode }) {
  return (
    <Card className="p-5 sm:p-6">
      <div className="mb-5 flex items-start justify-between gap-3">
        <div className="flex items-start gap-3">
          <div className="grid size-8 shrink-0 place-items-center rounded-lg bg-accent-soft text-accent">
            <Icon className="size-4" aria-hidden />
          </div>
          <div>
            <h2 className="text-[15px] font-semibold">{title}</h2>
            {hint && <p className="mt-0.5 text-[13px] text-ink-muted">{hint}</p>}
          </div>
        </div>
        {aside}
      </div>
      {children}
    </Card>
  );
}

type Personal = {
  phone: string;
  personal_email: string;
  date_of_birth: string;
  gender: string;
  address: Address;
  emergency_contacts: EmergencyContact[];
};

function ProfileForms({ p, onSaved }: { p: EmployeeProfile; onSaved: (p: EmployeeProfile) => void }) {
  const { t, locale } = useI18n();
  const { api } = useCompany();
  const shiftsFetcher = useCallback(() => api<Shift[]>("/api/v1/shifts"), [api]);
  const { data: shifts } = useResource(p.can_edit_employment ? shiftsFetcher : null);
  const [form, setForm] = useState<Personal>({
    phone: p.phone ?? "",
    personal_email: p.personal_email ?? "",
    date_of_birth: p.date_of_birth ?? "",
    gender: p.gender ?? "",
    address: p.address,
    emergency_contacts: p.emergency_contacts,
  });
  const [job, setJob] = useState({ employment_type: p.employment_type, probation_ends_on: p.probation_ends_on ?? "", shift_id: p.shift_id ?? "" });
  const [busy, setBusy] = useState<string>();
  const [saved, setSaved] = useState<string>();
  const [errors, setErrors] = useState<Record<string, FormErrors>>({});
  const ro = !p.can_edit_personal;

  const save = async (section: string, body: Record<string, unknown>) => {
    setBusy(section);
    setSaved(undefined);
    setErrors((e) => ({ ...e, [section]: { fields: {} } }));
    try {
      const next = await api<EmployeeProfile>(`/api/v1/employees/${p.membership_id}`, { method: "PATCH", body: { ...body, version: p.version } });
      onSaved(next);
      setSaved(section);
    } catch (err) {
      setErrors((e) => ({ ...e, [section]: toFormErrors(err) }));
    } finally {
      setBusy(undefined);
    }
  };

  const personalErr = errors.personal ?? { fields: {} };
  const contactErr = errors.contacts ?? { fields: {} };
  const jobErr = errors.job ?? { fields: {} };
  const setContact = (i: number, k: keyof EmergencyContact, v: string) =>
    setForm((f) => ({ ...f, emergency_contacts: f.emergency_contacts.map((c, j) => (j === i ? { ...c, [k]: v } : c)) }));

  return (
    <>
      <Section icon={UserRound} title={t("employee.personal")} hint={t("employee.personalHint")}>
        <form
          noValidate
          onSubmit={(e: FormEvent) => {
            e.preventDefault();
            void save("personal", {
              phone: form.phone,
              personal_email: form.personal_email,
              date_of_birth: form.date_of_birth || null,
              gender: form.gender || null,
              address: form.address,
            });
          }}
          className="flex flex-col gap-5"
        >
          {personalErr.form && <Alert tone="danger">{personalErr.form}</Alert>}
          <div className="grid gap-4 sm:grid-cols-2">
            <Field label={t("field.phone")} htmlFor="e-phone" error={fieldMessage(t("field.phone"), personalErr.fields.phone)}>
              <Input id="e-phone" type="tel" value={form.phone} onChange={(e) => setForm((f) => ({ ...f, phone: e.target.value }))} disabled={ro} />
            </Field>
            <Field label={t("employee.personalEmail")} htmlFor="e-pemail" error={fieldMessage(t("employee.personalEmail"), personalErr.fields.personal_email)}>
              <Input id="e-pemail" type="email" value={form.personal_email} onChange={(e) => setForm((f) => ({ ...f, personal_email: e.target.value }))} disabled={ro} />
            </Field>
            <Field label={t("employee.dob")} htmlFor="e-dob" error={fieldMessage(t("employee.dob"), personalErr.fields.date_of_birth)}>
              <Input id="e-dob" type="date" max={isoDate(new Date())} value={form.date_of_birth} onChange={(e) => setForm((f) => ({ ...f, date_of_birth: e.target.value }))} disabled={ro} />
            </Field>
            <Field label={t("employee.gender")} htmlFor="e-gender">
              <Select id="e-gender" value={form.gender} onChange={(e) => setForm((f) => ({ ...f, gender: e.target.value }))} disabled={ro}>
                <option value="">{t("common.notSet")}</option>
                {(["female", "male", "other", "undisclosed"] as const).map((g) => (
                  <option key={g} value={g}>
                    {t(`employee.gender.${g}`)}
                  </option>
                ))}
              </Select>
            </Field>
          </div>
          <AddressFields idPrefix="e" value={form.address} onChange={(address) => setForm((f) => ({ ...f, address }))} disabled={ro} />
          {!ro && (
            <div className="flex items-center justify-end gap-3">
              {saved === "personal" && <span className="text-[13px] text-success">{t("common.saved")}</span>}
              <Button type="submit" variant="primary" loading={busy === "personal"}>
                {t("common.save")}
              </Button>
            </div>
          )}
        </form>
      </Section>

      <Section icon={HeartPulse} title={t("employee.emergency")} hint={t("employee.emergencyHint")}>
        {contactErr.form && <Alert tone="danger">{contactErr.form}</Alert>}
        {contactErr.fields.emergency_contacts && <Alert tone="danger">{contactErr.fields.emergency_contacts}</Alert>}
        {form.emergency_contacts.length === 0 && <p className="text-[13px] text-ink-muted">{t("employee.noContacts")}</p>}
        <ul className="flex flex-col gap-3">
          {form.emergency_contacts.map((c, i) => (
            <li key={i} className="grid gap-3 rounded-lg border border-border p-3 sm:grid-cols-[1fr_1fr_1fr_auto] sm:items-end">
              <Field label={t("org.field.name")} htmlFor={`c-name-${i}`}>
                <Input id={`c-name-${i}`} value={c.name} onChange={(e) => setContact(i, "name", e.target.value)} disabled={ro} />
              </Field>
              <Field label={t("employee.relationship")} htmlFor={`c-rel-${i}`}>
                <Input id={`c-rel-${i}`} value={c.relationship ?? ""} onChange={(e) => setContact(i, "relationship", e.target.value)} disabled={ro} />
              </Field>
              <Field label={t("field.phone")} htmlFor={`c-phone-${i}`}>
                <Input id={`c-phone-${i}`} type="tel" value={c.phone} onChange={(e) => setContact(i, "phone", e.target.value)} disabled={ro} />
              </Field>
              {!ro && (
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={t("common.deleteItem", { name: c.name || t("employee.contact") })}
                  onClick={() => setForm((f) => ({ ...f, emergency_contacts: f.emergency_contacts.filter((_, j) => j !== i) }))}
                >
                  <Trash2 className="size-4" />
                </Button>
              )}
            </li>
          ))}
        </ul>
        {!ro && (
          <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
            <Button
              size="sm"
              disabled={form.emergency_contacts.length >= 5}
              onClick={() => setForm((f) => ({ ...f, emergency_contacts: [...f.emergency_contacts, { name: "", relationship: "", phone: "" }] }))}
            >
              <Plus className="size-4" aria-hidden />
              {t("employee.addContact")}
            </Button>
            <div className="flex items-center gap-3">
              {saved === "contacts" && <span className="text-[13px] text-success">{t("common.saved")}</span>}
              <Button variant="primary" loading={busy === "contacts"} onClick={() => void save("contacts", { emergency_contacts: form.emergency_contacts })}>
                {t("common.save")}
              </Button>
            </div>
          </div>
        )}
      </Section>

      <Section icon={BriefcaseBusiness} title={t("employee.employment")} hint={p.can_edit_employment ? t("employee.employmentHint") : t("employee.employmentReadOnly")}>
        {jobErr.form && <Alert tone="danger">{jobErr.form}</Alert>}
        <dl className="mb-5 grid gap-x-6 gap-y-3 text-[13px] sm:grid-cols-3">
          {[
            [t("people.field.employeeCode"), p.employee_code],
            [t("employee.joined"), p.joined_on && formatDate(locale, p.joined_on)],
            [t("employee.reportsTo"), p.reports_to_name],
          ].map(([k, v]) => (
            <div key={k as string}>
              <dt className="text-[11px] tracking-wide text-ink-subtle uppercase">{k}</dt>
              <dd className="mt-0.5 font-medium">{v || "—"}</dd>
            </div>
          ))}
        </dl>
        <div className="grid gap-4 sm:grid-cols-3">
          <Field label={t("employee.type")} htmlFor="j-type">
            <Select id="j-type" value={job.employment_type} onChange={(e) => setJob((j) => ({ ...j, employment_type: e.target.value as EmploymentType }))} disabled={!p.can_edit_employment}>
              {EMPLOYMENT.map((k) => (
                <option key={k} value={k}>
                  {t(`employee.type.${k}`)}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("employee.probation")} htmlFor="j-prob" error={fieldMessage(t("employee.probation"), jobErr.fields.probation_ends_on)}>
            <Input id="j-prob" type="date" value={job.probation_ends_on} onChange={(e) => setJob((j) => ({ ...j, probation_ends_on: e.target.value }))} disabled={!p.can_edit_employment} />
          </Field>
          <Field label={t("employee.shift")} htmlFor="j-shift" error={fieldMessage(t("employee.shift"), jobErr.fields.shift_id)}>
            {p.can_edit_employment ? (
              <Select id="j-shift" value={job.shift_id} onChange={(e) => setJob((j) => ({ ...j, shift_id: e.target.value }))}>
                <option value="">{t("employee.defaultShift")}</option>
                {shifts?.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name} ({s.start_time}–{s.end_time})
                  </option>
                ))}
              </Select>
            ) : (
              <Input id="j-shift" value={p.shift_name ?? "—"} disabled />
            )}
          </Field>
        </div>
        {p.can_edit_employment && (
          <div className="mt-5 flex items-center justify-end gap-3">
            {saved === "job" && <span className="text-[13px] text-success">{t("common.saved")}</span>}
            <Button
              variant="primary"
              loading={busy === "job"}
              onClick={() =>
                void save("job", { employment_type: job.employment_type, probation_ends_on: job.probation_ends_on || null, shift_id: job.shift_id || null })
              }
            >
              {t("common.save")}
            </Button>
          </div>
        )}
      </Section>
    </>
  );
}

function CompensationSection({ p }: { p: EmployeeProfile }) {
  const { t, locale } = useI18n();
  const { api } = useCompany();
  const fetcher = useCallback(() => api<Compensation[]>(`/api/v1/employees/${p.membership_id}/compensation`), [api, p.membership_id]);
  const { data, error, reload } = useResource(fetcher);
  const [form, setForm] = useState({ effective_from: isoDate(new Date()), amount: "", frequency: "monthly", note: "" });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [revealed, setRevealed] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      await api(`/api/v1/employees/${p.membership_id}/compensation`, { method: "POST", body: form });
      setForm((f) => ({ ...f, amount: "", note: "" }));
      setRevealed(true);
      await reload();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  const current = data?.[0];
  return (
    <Section
      icon={Banknote}
      title={t("employee.compensation")}
      hint={t("employee.compensationHint")}
      aside={
        <Badge tone="saffron">
          <Lock className="size-3" aria-hidden />
          {t("employee.confidential")}
        </Badge>
      }
    >
      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : !data ? (
        <SkeletonRows rows={2} />
      ) : !current ? (
        <p className="text-[13px] text-ink-muted">{t("employee.noSalary")}</p>
      ) : (
        <>
          <div className="flex flex-wrap items-end justify-between gap-3 rounded-lg border border-border bg-surface-sunken/50 p-4">
            <div>
              <div className="text-[11px] tracking-wide text-ink-subtle uppercase">{t("employee.currentPay")}</div>
              <div className="mt-1 font-mono text-[24px] font-semibold tabular-nums">
                {revealed ? formatMoney(locale, current.amount, current.currency) : "••••••"}
                <span className="ml-1.5 font-sans text-[13px] font-normal text-ink-muted">/ {t(`employee.freq.${current.frequency}`)}</span>
              </div>
              <div className="mt-0.5 text-[12px] text-ink-subtle">{t("employee.since", { date: formatDate(locale, current.effective_from) })}</div>
            </div>
            <Button size="sm" variant="ghost" onClick={() => setRevealed((r) => !r)} aria-pressed={revealed}>
              {revealed ? t("employee.hide") : t("employee.reveal")}
            </Button>
          </div>
          {revealed && data.length > 1 && (
            <table className="mt-4 w-full text-[13px]">
              <caption className="sr-only">{t("employee.history")}</caption>
              <thead>
                <tr className="text-left text-[11px] tracking-wide text-ink-subtle uppercase">
                  <th className="py-2 font-medium">{t("employee.effective")}</th>
                  <th className="py-2 font-medium">{t("employee.amount")}</th>
                  <th className="hidden py-2 font-medium sm:table-cell">{t("employee.note")}</th>
                  <th className="hidden py-2 font-medium sm:table-cell">{t("employee.recordedBy")}</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-border">
                {data.map((c) => (
                  <tr key={c.id}>
                    <td className="py-2">{formatDate(locale, c.effective_from)}</td>
                    <td className="py-2 font-mono tabular-nums">
                      {formatMoney(locale, c.amount, c.currency)} <span className="font-sans text-ink-subtle">/ {t(`employee.freq.${c.frequency}`)}</span>
                    </td>
                    <td className="hidden py-2 text-ink-muted sm:table-cell">{c.note ?? "—"}</td>
                    <td className="hidden py-2 text-ink-muted sm:table-cell">{c.recorded_by_name ?? "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </>
      )}
      {p.can_edit_salary && (
        <form onSubmit={submit} noValidate className="mt-5 grid gap-4 border-t border-border pt-5 sm:grid-cols-4 sm:items-end">
          {errors.form && (
            <div className="sm:col-span-4">
              <Alert tone="danger">{errors.form}</Alert>
            </div>
          )}
          <Field label={t("employee.effective")} htmlFor="s-from" error={fieldMessage(t("employee.effective"), errors.fields.effective_from)}>
            <Input id="s-from" type="date" value={form.effective_from} onChange={(e) => setForm((f) => ({ ...f, effective_from: e.target.value }))} />
          </Field>
          <Field label={t("employee.amount")} htmlFor="s-amount" error={fieldMessage(t("employee.amount"), errors.fields.amount)}>
            <Input id="s-amount" inputMode="decimal" value={form.amount} onChange={(e) => setForm((f) => ({ ...f, amount: e.target.value }))} className="font-mono" autoComplete="off" />
          </Field>
          <Field label={t("employee.frequency")} htmlFor="s-freq">
            <Select id="s-freq" value={form.frequency} onChange={(e) => setForm((f) => ({ ...f, frequency: e.target.value }))}>
              {(["monthly", "annual", "hourly"] as const).map((k) => (
                <option key={k} value={k}>
                  {t(`employee.freq.${k}`)}
                </option>
              ))}
            </Select>
          </Field>
          <Button type="submit" variant="primary" loading={busy} disabled={!form.amount.trim()}>
            {t("employee.recordPay")}
          </Button>
          <Field label={t("employee.note")} htmlFor="s-note" className="sm:col-span-4">
            <Input id="s-note" value={form.note} onChange={(e) => setForm((f) => ({ ...f, note: e.target.value }))} placeholder={t("employee.notePlaceholder")} />
          </Field>
        </form>
      )}
    </Section>
  );
}

function EmployeeView() {
  const { t } = useI18n();
  const { api, access } = useCompany();
  const params = useSearchParams();
  const id = params.get("id") ?? access?.membership_id ?? null;
  const fetcher = useCallback(() => api<EmployeeProfile>(`/api/v1/employees/${id}`), [api, id]);
  const { data: p, error, loading, setData } = useResource(id ? fetcher : null);
  const self = id === access?.membership_id;

  if (error) return <Alert tone="danger">{toFormErrors(error).form}</Alert>;
  if (loading || !p)
    return (
      <Card>
        <SkeletonRows rows={4} />
      </Card>
    );
  return (
    <>
      <PageHeader
        eyebrow={self ? t("employee.myProfile") : t("employee.profile")}
        title={p.full_name}
        description={[p.job_title, p.department_name, p.branch_name].filter(Boolean).join(" · ") || p.email}
        actions={<MemberAvatar name={p.full_name} seed={p.user_id} size="lg" dim={p.status !== "active"} />}
      />
      <div className="flex flex-col gap-5">
        <ProfileForms key={`${p.membership_id}:${p.version}`} p={p} onSaved={(n) => setData(() => n)} />
        {p.can_view_salary && <CompensationSection p={p} />}
        <RecordDocuments recordType="employee" recordId={p.membership_id} />
      </div>
    </>
  );
}

export default function EmployeePage() {
  return (
    <Suspense>
      <EmployeeView />
    </Suspense>
  );
}
