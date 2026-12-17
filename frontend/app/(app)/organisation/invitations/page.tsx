"use client";

import { useCallback, useState, type FormEvent } from "react";
import { Mail, MailPlus, RotateCw, Send, XCircle } from "lucide-react";

import { Badge, type BadgeTone } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardBody, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { ConfirmDialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Branch, Department, Invitation, Role } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { departmentTree, roleLabel } from "@/lib/org";
import { useResource } from "@/lib/use-resource";

const tone: Record<Invitation["status"], BadgeTone> = { pending: "info", accepted: "success", revoked: "neutral", expired: "warning" };
const blank = { email: "", role_id: "", branch_id: "", department_id: "", job_title: "" };

export default function InvitationsPage() {
  const { t, formatRelative } = useI18n();
  const { api, can, active } = useCompany();
  const fetcher = useCallback(async () => {
    const opt = <T,>(perm: string, path: string) => (can(perm) ? api<T[]>(path) : Promise.resolve([] as T[]));
    const [invitations, roles, branches, departments] = await Promise.all([
      api<Invitation[]>("/api/v1/invitations"),
      can("company.members.assign") ? opt<Role>("company.roles.view", "/api/v1/roles") : Promise.resolve([] as Role[]),
      opt<Branch>("company.branches.view", "/api/v1/branches"),
      opt<Department>("company.departments.view", "/api/v1/departments"),
    ]);
    return { invitations, roles: roles.filter((r) => r.assignable), branches, departments };
  }, [api, can]);
  const { data, loading, error, reload } = useResource(active ? fetcher : null);
  const [form, setForm] = useState(blank);
  const [busy, setBusy] = useState<string | null>(null);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [sentTo, setSentTo] = useState<string | null>(null);
  const [revoking, setRevoking] = useState<Invitation | null>(null);
  const [revokeError, setRevokeError] = useState<string>();

  const send = async (body: Record<string, unknown>, marker: string) => {
    setBusy(marker);
    setErrors({ fields: {} });
    setSentTo(null);
    try {
      const inv = await api<Invitation>("/api/v1/invitations", { method: "POST", body });
      setSentTo(inv.email);
      if (marker === "form") setForm(blank);
      await reload();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(null);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void send(
      {
        email: form.email,
        role_id: form.role_id || null,
        branch_id: form.branch_id || null,
        department_id: form.department_id || null,
        job_title: form.job_title || null,
      },
      "form",
    );
  };

  const revoke = async () => {
    if (!revoking) return;
    setBusy("revoke");
    setRevokeError(undefined);
    try {
      await api(`/api/v1/invitations/${revoking.id}`, { method: "DELETE" });
      setRevoking(null);
      await reload();
    } catch (err) {
      setRevokeError(toFormErrors(err).form);
    } finally {
      setBusy(null);
    }
  };

  const f = (k: string, label: string) => fieldMessage(label, errors.fields[k]);
  const set = (k: keyof typeof blank) => (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) =>
    setForm((x) => ({ ...x, [k]: e.target.value }));

  return (
    <>
      <PageHeader title={t("nav.invitations")} description={t("invitations.subtitle")} />
      <Card className="mb-6">
        <CardHeader>
          <div>
            <CardTitle>{t("invitations.new")}</CardTitle>
            <CardDescription>{t("invitations.newHint")}</CardDescription>
          </div>
          <MailPlus className="size-5 text-ink-subtle" aria-hidden />
        </CardHeader>
        <CardBody>
          <form onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {errors.form && (
              <div className="sm:col-span-2 lg:col-span-3">
                <Alert tone="danger">{errors.form}</Alert>
              </div>
            )}
            {sentTo && (
              <div className="sm:col-span-2 lg:col-span-3">
                <Alert tone="success">{t("invitations.sent", { email: sentTo })}</Alert>
              </div>
            )}
            <Field label={t("field.email")} htmlFor="i-email" error={f("email", t("field.email"))}>
              <Input id="i-email" type="email" autoComplete="off" value={form.email} onChange={set("email")} invalid={!!errors.fields.email} placeholder="name@company.in" />
            </Field>
            <Field label={t("people.field.jobTitle")} htmlFor="i-title" error={f("job_title", t("people.field.jobTitle"))}>
              <Input id="i-title" value={form.job_title} onChange={set("job_title")} />
            </Field>
            {(data?.roles.length ?? 0) > 0 && (
              <Field label={t("people.roles.role")} htmlFor="i-role" error={f("role_id", t("people.roles.role"))}>
                <Select id="i-role" value={form.role_id} onChange={set("role_id")}>
                  <option value="">{t("invitations.noRole")}</option>
                  {data!.roles.map((r) => (
                    <option key={r.id} value={r.id}>{roleLabel(r, t)}</option>
                  ))}
                </Select>
              </Field>
            )}
            {(data?.branches.length ?? 0) > 0 && (
              <Field label={t("org.field.branch")} htmlFor="i-branch" error={f("branch_id", t("org.field.branch"))}>
                <Select id="i-branch" value={form.branch_id} onChange={set("branch_id")}>
                  <option value="">{t("common.none")}</option>
                  {data!.branches.map((b) => (
                    <option key={b.id} value={b.id}>{b.name}</option>
                  ))}
                </Select>
              </Field>
            )}
            {(data?.departments.length ?? 0) > 0 && (
              <Field label={t("org.field.department")} htmlFor="i-dept" error={f("department_id", t("org.field.department"))}>
                <Select id="i-dept" value={form.department_id} onChange={set("department_id")}>
                  <option value="">{t("common.none")}</option>
                  {departmentTree(data!.departments).map((d) => (
                    <option key={d.id} value={d.id}>{"\u2003".repeat(d.depth)}{d.name}</option>
                  ))}
                </Select>
              </Field>
            )}
            <div className="flex items-end justify-end sm:col-span-2 lg:col-span-1 lg:col-start-3">
              <Button type="submit" variant="primary" loading={busy === "form"} disabled={!form.email.trim()} className="w-full justify-center sm:w-auto">
                <Send className="size-4" aria-hidden />
                {t("invitations.send")}
              </Button>
            </div>
          </form>
        </CardBody>
      </Card>

      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : (
        <Card className="overflow-hidden">
          <CardHeader className="border-b border-border pb-4">
            <CardTitle>{t("invitations.recent")}</CardTitle>
          </CardHeader>
          {loading && !data ? (
            <SkeletonRows rows={3} />
          ) : !data?.invitations.length ? (
            <EmptyState icon={Mail} title={t("invitations.empty")} description={t("invitations.emptyHint")} />
          ) : (
            <ul className="divide-y divide-border">
              {data.invitations.map((inv) => (
                <li key={inv.id} className="flex flex-wrap items-center gap-x-4 gap-y-2 px-5 py-3.5">
                  <div className="min-w-0 flex-1 basis-60">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-[14px] font-medium">{inv.email}</span>
                      <Badge tone={tone[inv.status]}>{t(`invitations.status.${inv.status}`)}</Badge>
                    </div>
                    <div className="mt-0.5 truncate text-[12.5px] text-ink-subtle">
                      {[inv.role_name, inv.job_title, inv.branch_name, inv.department_name].filter(Boolean).join(" · ") || t("invitations.noDetails")}
                    </div>
                  </div>
                  <div className="text-[12.5px] text-ink-muted">
                    {inv.status === "pending"
                      ? t("invitations.expires", { when: formatRelative(new Date(inv.expires_at)) })
                      : inv.status === "accepted" && inv.accepted_at
                        ? t("invitations.acceptedWhen", { when: formatRelative(new Date(inv.accepted_at)) })
                        : t("invitations.sentBy", { name: inv.invited_by_name ?? "—", when: formatRelative(new Date(inv.created_at)) })}
                  </div>
                  <div className="flex gap-1">
                    {(inv.status === "pending" || inv.status === "expired") && (
                      <Button size="sm" variant="ghost" loading={busy === inv.id}
                        onClick={() => void send({ email: inv.email, role_id: inv.role_id, branch_id: inv.branch_id, department_id: inv.department_id, job_title: inv.job_title }, inv.id)}>
                        {busy !== inv.id && <RotateCw className="size-3.5" aria-hidden />}
                        {t("invitations.resend")}
                      </Button>
                    )}
                    {inv.status === "pending" && (
                      <Button size="sm" variant="ghost" className="text-danger hover:text-danger" onClick={() => setRevoking(inv)}>
                        <XCircle className="size-3.5" aria-hidden />
                        {t("invitations.revoke")}
                      </Button>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          )}
        </Card>
      )}
      <ConfirmDialog
        open={!!revoking}
        onClose={() => {
          setRevoking(null);
          setRevokeError(undefined);
        }}
        onConfirm={() => void revoke()}
        title={t("invitations.revokeTitle")}
        description={t("invitations.revokeBody", { email: revoking?.email ?? "" })}
        confirmLabel={t("invitations.revoke")}
        busy={busy === "revoke"}
        error={revokeError}
      />
    </>
  );
}
