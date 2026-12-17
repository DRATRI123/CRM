"use client";

import Link from "next/link";
import { useMemo, useState, type FormEvent } from "react";
import { Crown, Plus, ShieldOff, ShieldCheck, UserMinus, X } from "lucide-react";

import { MemberAvatar } from "@/components/org/member-avatar";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { Branch, Department, Member, Role, RoleAssignment } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { departmentTree, reportIds, roleLabel } from "@/lib/org";

type Lookups = { members: Member[]; branches: Branch[]; departments: Department[]; roles: Role[] };

function Section({ title, hint, children }: { title: string; hint?: string; children: React.ReactNode }) {
  return (
    <section className="border-t border-border pt-5 first:border-t-0 first:pt-0">
      <h3 className="text-[13px] font-semibold">{title}</h3>
      {hint && <p className="mt-0.5 text-[12.5px] text-ink-muted">{hint}</p>}
      <div className="mt-4">{children}</div>
    </section>
  );
}

export function MemberSheet({
  member,
  open,
  onClose,
  onChanged,
  lookups,
}: {
  member: Member | null;
  open: boolean;
  onClose: () => void;
  onChanged: (m: Member | null) => void;
  lookups: Lookups;
}) {
  const { t } = useI18n();
  const { me } = useAuth();
  const { api, can, access } = useCompany();
  const [form, setForm] = useState({ job_title: "", employee_code: "", branch_id: "", department_id: "", reports_to_id: "" });
  const [assignments, setAssignments] = useState<RoleAssignment[]>([]);
  const [draft, setDraft] = useState({ role_id: "", branch_id: "", department_id: "" });
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [roleError, setRoleError] = useState<string>();
  const [busy, setBusy] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [removeError, setRemoveError] = useState<string>();
  const [loadedFor, setLoadedFor] = useState<string | undefined>();

  const key = open && member ? `${member.id}:${member.version}:${JSON.stringify(member.roles)}` : undefined;
  if (key !== loadedFor) {
    setLoadedFor(key);
    if (member) {
      setForm({
        job_title: member.job_title ?? "",
        employee_code: member.employee_code ?? "",
        branch_id: member.branch_id ?? "",
        department_id: member.department_id ?? "",
        reports_to_id: member.reports_to_id ?? "",
      });
      setAssignments(member.roles);
    }
    setErrors({ fields: {} });
    setRoleError(undefined);
  }

  const blockedManagers = useMemo(() => (member ? reportIds(lookups.members, member.id) : new Set<string>()), [member, lookups.members]);
  const managers = lookups.members.filter((m) => m.status === "active" && !blockedManagers.has(m.id));
  const depts = departmentTree(lookups.departments);
  const assignable = lookups.roles.filter((r) => r.assignable);
  const roleName = (id: string) => {
    const r = lookups.roles.find((x) => x.id === id);
    return r ? roleLabel(r, t) : (assignments.find((a) => a.role_id === id)?.role_name ?? "—");
  };

  if (!member) return null;
  const isSelf = member.user_id === me?.user.id;
  const iAmOwner = !!access?.is_owner;
  const ownerLocked = member.is_owner && !iAmOwner;
  const canEdit = can("company.members.edit") && !ownerLocked;
  const canAssign = can("company.members.assign") && !ownerLocked && (!isSelf || iAmOwner) && lookups.roles.length > 0;
  const canRemove = can("company.members.delete") && !ownerLocked && !isSelf;
  const flash = (what: string) => {
    setSaved(what);
    setTimeout(() => setSaved((s) => (s === what ? null : s)), 2000);
  };

  const patch = async (body: Record<string, unknown>, what: string) => {
    setBusy(what);
    setErrors({ fields: {} });
    try {
      const updated = await api<Member>(`/api/v1/members/${member.id}`, { method: "PATCH", body: { ...body, version: member.version } });
      onChanged(updated);
      flash(what);
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(null);
    }
  };

  const savePlacement = (e: FormEvent) => {
    e.preventDefault();
    void patch(
      {
        job_title: form.job_title,
        employee_code: form.employee_code,
        branch_id: form.branch_id || null,
        department_id: form.department_id || null,
        reports_to_id: form.reports_to_id || null,
      },
      "placement",
    );
  };

  const saveRoles = async (next: RoleAssignment[]) => {
    setBusy("roles");
    setRoleError(undefined);
    try {
      const updated = await api<Member>(`/api/v1/members/${member.id}/roles`, {
        method: "PUT",
        body: { assignments: next.map(({ role_id, branch_id, department_id }) => ({ role_id, branch_id: branch_id ?? null, department_id: department_id ?? null })) },
      });
      onChanged(updated);
      setDraft({ role_id: "", branch_id: "", department_id: "" });
      flash("roles");
    } catch (err) {
      setRoleError(toFormErrors(err).form ?? Object.values(toFormErrors(err).fields)[0]);
    } finally {
      setBusy(null);
    }
  };

  const remove = async () => {
    setBusy("remove");
    setRemoveError(undefined);
    try {
      await api(`/api/v1/members/${member.id}`, { method: "DELETE" });
      setConfirmRemove(false);
      onChanged(null);
      onClose();
    } catch (err) {
      setRemoveError(toFormErrors(err).form);
    } finally {
      setBusy(null);
    }
  };

  const f = (k: string, label: string) => fieldMessage(label, errors.fields[k]);
  const scopeLabel = (a: RoleAssignment) =>
    [a.branch_id && lookups.branches.find((b) => b.id === a.branch_id)?.name, a.department_id && lookups.departments.find((d) => d.id === a.department_id)?.name]
      .filter(Boolean)
      .join(" · ") || t("people.roles.everywhere");

  return (
    <>
      <Dialog side open={open} onClose={onClose} title={member.full_name} description={member.email}>
        <div className="flex flex-col gap-6">
          <div className="flex items-center gap-3 rounded-lg border border-border bg-surface p-3.5">
            <MemberAvatar name={member.full_name} seed={member.user_id} size="lg" dim={member.status !== "active"} />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-1.5">
                {member.is_owner && <Badge tone="saffron"><Crown className="size-3" aria-hidden />{t("company.role.owner")}</Badge>}
                {member.status === "suspended" && <Badge tone="warning">{t("status.suspended")}</Badge>}
                {member.status === "left" && <Badge>{t("status.left")}</Badge>}
                {isSelf && <Badge tone="accent">{t("people.you")}</Badge>}
              </div>
              <div className="mt-1 truncate text-[13px] text-ink-muted">{member.job_title ?? t("people.noTitle")}</div>
            </div>
            {(isSelf || can("hr.employees.view")) && (
              <Link href={`/hr/employee?id=${member.id}`} className="shrink-0 text-[13px] font-medium text-accent hover:underline">
                {t("people.openProfile")}
              </Link>
            )}
          </div>

          {errors.form && <Alert tone="danger">{errors.form}</Alert>}
          {ownerLocked && <Alert tone="info">{t("people.ownerLocked")}</Alert>}

          <Section title={t("people.placement")} hint={t("people.placementHint")}>
            <form onSubmit={savePlacement} noValidate className="grid gap-4 sm:grid-cols-2">
              <Field label={t("people.field.jobTitle")} htmlFor="m-title" error={f("job_title", t("people.field.jobTitle"))}>
                <Input id="m-title" value={form.job_title} onChange={(e) => setForm((x) => ({ ...x, job_title: e.target.value }))} disabled={!canEdit} />
              </Field>
              <Field label={t("people.field.employeeCode")} htmlFor="m-code" error={f("employee_code", t("people.field.employeeCode"))}>
                <Input id="m-code" value={form.employee_code} onChange={(e) => setForm((x) => ({ ...x, employee_code: e.target.value }))} disabled={!canEdit} invalid={!!errors.fields.employee_code} className="font-mono" />
              </Field>
              <Field label={t("org.field.branch")} htmlFor="m-branch" error={f("branch_id", t("org.field.branch"))}>
                <Select id="m-branch" value={form.branch_id} onChange={(e) => setForm((x) => ({ ...x, branch_id: e.target.value }))} disabled={!canEdit}>
                  <option value="">{t("common.none")}</option>
                  {lookups.branches.map((b) => (
                    <option key={b.id} value={b.id}>{b.name}</option>
                  ))}
                </Select>
              </Field>
              <Field label={t("org.field.department")} htmlFor="m-dept" error={f("department_id", t("org.field.department"))}>
                <Select id="m-dept" value={form.department_id} onChange={(e) => setForm((x) => ({ ...x, department_id: e.target.value }))} disabled={!canEdit}>
                  <option value="">{t("common.none")}</option>
                  {depts.map((d) => (
                    <option key={d.id} value={d.id}>{"\u2003".repeat(d.depth)}{d.name}</option>
                  ))}
                </Select>
              </Field>
              <Field label={t("people.field.manager")} htmlFor="m-manager" className="sm:col-span-2" error={f("reports_to_id", t("people.field.manager"))}>
                <Select id="m-manager" value={form.reports_to_id} onChange={(e) => setForm((x) => ({ ...x, reports_to_id: e.target.value }))} disabled={!canEdit} invalid={!!errors.fields.reports_to_id}>
                  <option value="">{t("people.noManager")}</option>
                  {!managers.some((m) => m.id === form.reports_to_id) && form.reports_to_id && (
                    <option value={form.reports_to_id}>{member.reports_to_name ?? "—"}</option>
                  )}
                  {managers.map((m) => (
                    <option key={m.id} value={m.id}>{m.full_name}{m.job_title ? ` — ${m.job_title}` : ""}</option>
                  ))}
                </Select>
              </Field>
              {canEdit && member.status !== "left" && (
                <div className="flex items-center justify-end gap-3 sm:col-span-2">
                  {saved === "placement" && <span className="text-[13px] text-success">{t("common.saved")}</span>}
                  <Button type="submit" variant="primary" loading={busy === "placement"}>{t("common.save")}</Button>
                </div>
              )}
            </form>
          </Section>

          {member.status !== "left" && (
            <Section title={t("people.roles.title")} hint={t("people.roles.hint")}>
              {assignments.length === 0 ? (
                <p className="rounded-md border border-dashed border-border px-3 py-3 text-[13px] text-ink-muted">{member.is_owner ? t("people.roles.ownerHasAll") : t("people.roles.none")}</p>
              ) : (
                <ul className="flex flex-col gap-2">
                  {assignments.map((a) => {
                    const removable = canAssign && lookups.roles.find((r) => r.id === a.role_id)?.assignable;
                    return (
                      <li key={`${a.role_id}:${a.branch_id ?? ""}:${a.department_id ?? ""}`} className="flex items-center gap-3 rounded-md border border-border bg-surface px-3 py-2">
                        <ShieldCheck className="size-4 shrink-0 text-accent" aria-hidden />
                        <div className="min-w-0 flex-1">
                          <div className="text-[13.5px] font-medium">{roleName(a.role_id)}</div>
                          <div className="text-[12px] text-ink-subtle">{scopeLabel(a)}</div>
                        </div>
                        {removable && (
                          <Button variant="ghost" size="icon" aria-label={t("people.roles.remove", { name: roleName(a.role_id) })} loading={busy === "roles"}
                            onClick={() => void saveRoles(assignments.filter((x) => x !== a))}>
                            {busy !== "roles" && <X className="size-4" />}
                          </Button>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
              {canAssign && assignable.length > 0 && (
                <div className="mt-3 grid gap-3 rounded-lg border border-border bg-surface-sunken/50 p-3 sm:grid-cols-2 sm:items-end">
                  <Field label={t("people.roles.role")} htmlFor="r-role">
                    <Select id="r-role" value={draft.role_id} onChange={(e) => setDraft((d) => ({ ...d, role_id: e.target.value }))}>
                      <option value="">{t("people.roles.choose")}</option>
                      {assignable.map((r) => (
                        <option key={r.id} value={r.id}>{roleLabel(r, t)}</option>
                      ))}
                    </Select>
                  </Field>
                  <Field label={t("people.roles.limitBranch")} htmlFor="r-branch">
                    <Select id="r-branch" value={draft.branch_id} onChange={(e) => setDraft((d) => ({ ...d, branch_id: e.target.value }))}>
                      <option value="">{t("people.roles.anyBranch")}</option>
                      {lookups.branches.map((b) => (
                        <option key={b.id} value={b.id}>{b.name}</option>
                      ))}
                    </Select>
                  </Field>
                  <Field label={t("people.roles.limitDepartment")} htmlFor="r-dept">
                    <Select id="r-dept" value={draft.department_id} onChange={(e) => setDraft((d) => ({ ...d, department_id: e.target.value }))}>
                      <option value="">{t("people.roles.anyDepartment")}</option>
                      {depts.map((d) => (
                        <option key={d.id} value={d.id}>{"\u2003".repeat(d.depth)}{d.name}</option>
                      ))}
                    </Select>
                  </Field>
                  <Button
                    variant="secondary"
                    disabled={!draft.role_id}
                    loading={busy === "roles"}
                    onClick={() => void saveRoles([...assignments, { role_id: draft.role_id, branch_id: draft.branch_id || null, department_id: draft.department_id || null }])}
                  >
                    <Plus className="size-4" aria-hidden />
                    {t("people.roles.add")}
                  </Button>
                </div>
              )}
              {roleError && <p className="mt-2 text-[13px] text-danger" role="alert">{roleError}</p>}
              {saved === "roles" && <p className="mt-2 text-[13px] text-success">{t("common.saved")}</p>}
            </Section>
          )}

          {member.status !== "left" && (canEdit || canRemove) && (
            <Section title={t("people.access")}>
              <div className="flex flex-col gap-2">
                {canEdit && !isSelf && (
                  <div className="flex items-center justify-between gap-3 rounded-md border border-border bg-surface px-3.5 py-3">
                    <div className="text-[13px]">
                      <div className="font-medium">{member.status === "active" ? t("people.suspend") : t("people.reactivate")}</div>
                      <div className="text-ink-muted">{member.status === "active" ? t("people.suspendHint") : t("people.reactivateHint")}</div>
                    </div>
                    <Button size="sm" loading={busy === "status"} onClick={() => void patch({ status: member.status === "active" ? "suspended" : "active" }, "status")}>
                      {member.status === "active" ? <ShieldOff className="size-4" aria-hidden /> : <ShieldCheck className="size-4" aria-hidden />}
                      {member.status === "active" ? t("people.suspend") : t("people.reactivate")}
                    </Button>
                  </div>
                )}
                {iAmOwner && member.status === "active" && (
                  <div className="flex items-center justify-between gap-3 rounded-md border border-border bg-surface px-3.5 py-3">
                    <div className="text-[13px]">
                      <div className="font-medium">{member.is_owner ? t("people.removeOwner") : t("people.makeOwner")}</div>
                      <div className="text-ink-muted">{t("people.ownerHint")}</div>
                    </div>
                    <Button size="sm" loading={busy === "owner"} onClick={() => void patch({ is_owner: !member.is_owner }, "owner")}>
                      <Crown className="size-4" aria-hidden />
                      {member.is_owner ? t("people.removeOwner") : t("people.makeOwner")}
                    </Button>
                  </div>
                )}
                {canRemove && (
                  <div className="flex items-center justify-between gap-3 rounded-md border border-danger/25 bg-danger-soft/40 px-3.5 py-3">
                    <div className="text-[13px]">
                      <div className="font-medium text-danger">{t("people.remove")}</div>
                      <div className="text-ink-muted">{t("people.removeHint")}</div>
                    </div>
                    <Button size="sm" variant="danger" onClick={() => setConfirmRemove(true)}>
                      <UserMinus className="size-4" aria-hidden />
                      {t("people.remove")}
                    </Button>
                  </div>
                )}
              </div>
            </Section>
          )}
        </div>
      </Dialog>
      <ConfirmDialog
        open={confirmRemove}
        onClose={() => {
          setConfirmRemove(false);
          setRemoveError(undefined);
        }}
        onConfirm={() => void remove()}
        title={t("people.removeTitle", { name: member.full_name })}
        description={t("people.removeBody")}
        confirmLabel={t("people.remove")}
        busy={busy === "remove"}
        error={removeError}
      />
    </>
  );
}
