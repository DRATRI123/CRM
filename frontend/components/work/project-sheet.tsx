"use client";

import { useState, type FormEvent } from "react";
import { Check } from "lucide-react";

import { OwnerSelect } from "@/components/crm/owner-select";
import { CustomerPicker, type PickedCustomer } from "@/components/sales/customer-picker";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Member, Project, ProjectDetail, ProjectStatus } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { PROJECT_COLORS, PROJECT_STATUSES } from "@/lib/work";

type Form = {
  code: string;
  name: string;
  customer: PickedCustomer | null;
  status: ProjectStatus;
  start_date: string;
  due_date: string;
  color: string;
  owner_user_id: string;
  member_ids: string[];
  description: string;
};

/** Suggest a project code from its name: initials or the first letters. */
export function suggestCode(name: string): string {
  const words = name
    .toUpperCase()
    .replace(/[^A-Z0-9 ]/g, " ")
    .split(/\s+/)
    .filter(Boolean);
  if (words.length === 0) return "";
  const initials = words.map((w) => w[0]).join("");
  const code = initials.length >= 2 ? initials : (words[0] ?? "").slice(0, 4);
  return /^[A-Z]/.test(code) ? code.slice(0, 6) : `P${code}`.slice(0, 6);
}

/** Create or edit a project. */
export function ProjectSheet({
  open,
  project,
  members,
  onClose,
  onSaved,
}: {
  open: boolean;
  project: Project | null;
  members: Member[];
  onClose: () => void;
  onSaved: (p: ProjectDetail) => void;
}) {
  const { t } = useI18n();
  const { me } = useAuth();
  const { api } = useCompany();
  const myId = me?.user.id ?? "";
  const initial = (): Form => ({
    code: project?.code ?? "",
    name: project?.name ?? "",
    customer: project?.customer_id ? { id: project.customer_id, name: project.customer_name ?? "" } : null,
    status: project?.status ?? "active",
    start_date: project?.start_date ?? "",
    due_date: project?.due_date ?? "",
    color: project?.color ?? PROJECT_COLORS[0]!,
    owner_user_id: project?.owner_user_id ?? myId,
    member_ids: [],
    description: project?.description ?? "",
  });
  const [form, setForm] = useState<Form>(initial);
  const [codeTouched, setCodeTouched] = useState(false);
  const [key, setKey] = useState<string>();
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const k = open ? (project ? `${project.id}:${project.version}` : "new") : undefined;
  if (k !== key) {
    setKey(k);
    setForm(initial());
    setCodeTouched(!!project);
    setErrors({ fields: {} });
  }
  const set = <F extends keyof Form>(f: F, v: Form[F]) => setForm((x) => ({ ...x, [f]: v }));
  const err = (f: string, label: string) => fieldMessage(label, errors.fields[f]);
  const toggleMember = (id: string) =>
    setForm((x) => ({ ...x, member_ids: x.member_ids.includes(id) ? x.member_ids.filter((m) => m !== id) : [...x.member_ids, id] }));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const saved = project
        ? await api<ProjectDetail>(`/api/v1/projects/${project.id}`, {
            method: "PATCH",
            body: {
              version: project.version,
              code: form.code,
              name: form.name,
              customer_id: form.customer?.id ?? null,
              status: form.status,
              start_date: form.start_date || null,
              due_date: form.due_date || null,
              color: form.color,
              owner_user_id: members.length > 0 ? form.owner_user_id || undefined : undefined,
              description: form.description || null,
            },
          })
        : await api<ProjectDetail>("/api/v1/projects", {
            method: "POST",
            body: {
              code: form.code,
              name: form.name,
              customer_id: form.customer?.id,
              status: form.status,
              start_date: form.start_date || undefined,
              due_date: form.due_date || undefined,
              color: form.color,
              owner_user_id: members.length > 0 ? form.owner_user_id || undefined : undefined,
              member_ids: form.member_ids,
              description: form.description || undefined,
            },
          });
      onSaved(saved);
      onClose();
    } catch (ex) {
      setErrors(toFormErrors(ex));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      side
      title={project ? t("work.project.edit") : t("work.project.new")}
      description={project ? undefined : t("work.project.newHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="project-form" variant="primary" loading={busy}>
            {project ? t("common.save") : t("work.project.create")}
          </Button>
        </>
      }
    >
      <form id="project-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-3">
        {errors.form && (
          <div className="sm:col-span-3">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("work.field.projectName")} htmlFor="p-name" error={err("name", t("work.field.projectName"))} className="sm:col-span-2">
          <Input
            id="p-name"
            value={form.name}
            onChange={(e) => {
              const name = e.target.value;
              setForm((x) => ({ ...x, name, code: codeTouched ? x.code : suggestCode(name) }));
            }}
            autoFocus
            autoComplete="off"
            invalid={!!errors.fields.name}
          />
        </Field>
        <Field label={t("work.field.code")} htmlFor="p-code" error={err("code", t("work.field.code"))} hint={t("work.field.codeHint")}>
          <Input
            id="p-code"
            value={form.code}
            onChange={(e) => {
              setCodeTouched(true);
              set("code", e.target.value.toUpperCase().replace(/[^A-Z0-9]/g, "").slice(0, 10));
            }}
            className="font-mono uppercase"
            autoComplete="off"
            invalid={!!errors.fields.code}
          />
        </Field>
        <Field label={t("work.field.customer")} htmlFor="p-customer" error={err("customer_id", t("work.field.customer"))} className="sm:col-span-3">
          <CustomerPicker id="p-customer" value={form.customer} onChange={(c) => set("customer", c)} invalid={!!errors.fields.customer_id} />
        </Field>
        <Field label={t("work.field.status")} htmlFor="p-status">
          <Select id="p-status" value={form.status} onChange={(e) => set("status", e.target.value as ProjectStatus)}>
            {PROJECT_STATUSES.map((s) => (
              <option key={s} value={s}>
                {t(`work.pstatus.${s}`)}
              </option>
            ))}
          </Select>
        </Field>
        <Field label={t("work.field.start")} htmlFor="p-start" error={err("start_date", t("work.field.start"))}>
          <Input id="p-start" type="date" value={form.start_date} onChange={(e) => set("start_date", e.target.value)} />
        </Field>
        <Field label={t("work.field.due")} htmlFor="p-due" error={err("due_date", t("work.field.due"))}>
          <Input id="p-due" type="date" value={form.due_date} onChange={(e) => set("due_date", e.target.value)} invalid={!!errors.fields.due_date} />
        </Field>
        <fieldset className="sm:col-span-3">
          <legend className="mb-1.5 text-[13px] font-medium">{t("work.field.color")}</legend>
          <div className="flex flex-wrap gap-2" role="radiogroup" aria-label={t("work.field.color")}>
            {PROJECT_COLORS.map((c) => (
              <button
                key={c}
                type="button"
                role="radio"
                aria-checked={form.color === c}
                aria-label={c}
                onClick={() => set("color", c)}
                className={cn("grid size-8 place-items-center rounded-full ring-offset-2 ring-offset-surface-raised transition-shadow", form.color === c && "ring-2 ring-ink")}
                style={{ backgroundColor: c }}
              >
                {form.color === c && <Check className="size-4 text-white" aria-hidden />}
              </button>
            ))}
          </div>
        </fieldset>
        {members.length > 0 && (
          <Field label={t("work.field.owner")} htmlFor="p-owner" error={err("owner_user_id", t("work.field.owner"))} className="sm:col-span-3">
            <OwnerSelect id="p-owner" value={form.owner_user_id} onChange={(v) => set("owner_user_id", v)} members={members} />
          </Field>
        )}
        {!project && members.length > 1 && (
          <fieldset className="sm:col-span-3">
            <legend className="mb-1.5 text-[13px] font-medium">{t("work.field.members")}</legend>
            <div className="flex max-h-48 flex-col gap-1 overflow-y-auto rounded-md border border-border p-1.5">
              {members
                .filter((m) => m.user_id !== form.owner_user_id)
                .map((m) => (
                  <label key={m.user_id} className="flex cursor-pointer items-center gap-2.5 rounded px-2 py-1.5 text-[13.5px] hover:bg-surface-sunken">
                    <input type="checkbox" checked={form.member_ids.includes(m.user_id)} onChange={() => toggleMember(m.user_id)} className="size-4 accent-[var(--accent)]" />
                    <span className="truncate">{m.display_name || m.full_name}</span>
                    {m.job_title && <span className="truncate text-[12px] text-ink-subtle">{m.job_title}</span>}
                  </label>
                ))}
            </div>
            <p className="mt-1.5 text-[12.5px] text-ink-subtle">{t("work.field.membersHint")}</p>
          </fieldset>
        )}
        <Field label={t("work.field.description")} htmlFor="p-desc" error={err("description", t("work.field.description"))} className="sm:col-span-3">
          <textarea
            id="p-desc"
            rows={4}
            value={form.description}
            onChange={(e) => set("description", e.target.value)}
            className="w-full resize-y rounded-md border border-border bg-surface-raised px-3 py-2 text-[13.5px] leading-6 outline-none focus:border-accent focus:ring-2 focus:ring-accent/20"
          />
        </Field>
      </form>
    </Dialog>
  );
}
