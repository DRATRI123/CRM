"use client";

import { useCallback, useMemo, useState, type FormEvent } from "react";
import { KeyRound, Lock, Plus, ShieldAlert, Trash2, Users } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { PermissionDef, Role, RoleDetail, RoleGrant, Scope } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { SCOPES, groupPermissions, maxScope, setGrant } from "@/lib/hr";
import { useI18n, type MessageKey } from "@/lib/i18n";
import { roleLabel } from "@/lib/org";
import { useResource } from "@/lib/use-resource";

type Draft = { name: string; description: string; permissions: RoleGrant[] };

function RoleEditor({
  roleId,
  open,
  onClose,
  onSaved,
  catalog,
}: {
  roleId: string | null;
  open: boolean;
  onClose: () => void;
  onSaved: () => void;
  catalog: PermissionDef[];
}) {
  const { t } = useI18n();
  const { api, access, can } = useCompany();
  const fetcher = useCallback(() => api<RoleDetail>(`/api/v1/roles/${roleId}`), [api, roleId]);
  const { data: role, error: loadError } = useResource(open && roleId ? fetcher : null);
  const [draft, setDraft] = useState<Draft>({ name: "", description: "", permissions: [] });
  const [loadedFor, setLoadedFor] = useState<string | undefined>();
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });

  const key = !open ? undefined : roleId ? (role ? `${role.id}:${role.version}` : undefined) : "new";
  if (key && key !== loadedFor) {
    setLoadedFor(key);
    setErrors({ fields: {} });
    setDraft(role && roleId ? { name: role.name, description: role.description ?? "", permissions: role.permissions } : { name: "", description: "", permissions: [] });
  }
  if (!open && loadedFor) setLoadedFor(undefined);

  const readOnly = roleId ? !role?.editable : !can("company.roles.create");
  const groups = useMemo(() => groupPermissions(catalog), [catalog]);
  const held = useMemo(() => new Map(access?.permissions.map((p) => [p.key, p.scopes]) ?? []), [access]);
  const grant = new Map(draft.permissions.map((g) => [g.key, g.scope]));
  const label = (k: string) => t(k as MessageKey);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const body = { name: draft.name, description: draft.description, permissions: draft.permissions };
      if (roleId && role) await api(`/api/v1/roles/${roleId}`, { method: "PATCH", body: { ...body, version: role.version } });
      else await api("/api/v1/roles", { method: "POST", body });
      onSaved();
      onClose();
    } catch (err) {
      setErrors(toFormErrors(err));
    } finally {
      setBusy(false);
    }
  };

  const title = roleId ? (role ? roleLabel(role, t) : t("common.loading")) : t("roles.new");
  return (
    <Dialog
      side
      open={open}
      onClose={onClose}
      title={title}
      description={role?.locked ? t("roles.lockedHint") : readOnly && roleId ? t("roles.readOnlyHint") : t("roles.editorHint")}
      className="sm:max-w-2xl"
      footer={
        readOnly ? (
          <Button onClick={onClose}>{t("common.close")}</Button>
        ) : (
          <>
            <Button variant="ghost" onClick={onClose}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" form="role-form" variant="primary" loading={busy}>
              {roleId ? t("common.save") : t("roles.create")}
            </Button>
          </>
        )
      }
    >
      {loadError ? (
        <Alert tone="danger">{toFormErrors(loadError).form}</Alert>
      ) : (
        <form id="role-form" onSubmit={submit} noValidate className="flex flex-col gap-6">
          {errors.form && <Alert tone="danger">{errors.form}</Alert>}
          <div className="grid gap-4">
            <Field label={t("org.field.name")} htmlFor="r-name" error={fieldMessage(t("org.field.name"), errors.fields.name)}>
              <Input
                id="r-name"
                value={draft.name}
                onChange={(e) => setDraft((d) => ({ ...d, name: e.target.value }))}
                disabled={readOnly || role?.is_system}
                invalid={!!errors.fields.name}
              />
            </Field>
            <Field label={t("roles.description")} htmlFor="r-desc" error={fieldMessage(t("roles.description"), errors.fields.description)}>
              <Input id="r-desc" value={draft.description} onChange={(e) => setDraft((d) => ({ ...d, description: e.target.value }))} disabled={readOnly} />
            </Field>
          </div>
          {errors.fields.permissions && <Alert tone="danger">{errors.fields.permissions}</Alert>}
          <div className="flex items-center justify-between">
            <h3 className="text-[13px] font-semibold">{t("roles.permissions")}</h3>
            <span className="font-mono text-[12px] text-ink-subtle tabular-nums">
              {t("roles.selected", { count: draft.permissions.length, total: catalog.length })}
            </span>
          </div>
          {groups.map((g) => (
            <section key={g.module} className="overflow-hidden rounded-lg border border-border">
              <h4 className="border-b border-border bg-surface-sunken/60 px-4 py-2 text-[11px] font-semibold tracking-wide text-ink-subtle uppercase">
                {label(`perm.module.${g.module}`)}
              </h4>
              <ul className="divide-y divide-border">
                {g.resources.flatMap((r) =>
                  r.permissions.map((p) => {
                    const top = maxScope(held.get(p.key), !!access?.is_owner);
                    const current = grant.get(p.key);
                    const allowed = top ? SCOPES.slice(0, SCOPES.indexOf(top) + 1) : [];
                    const disabled = readOnly || (!top && !current);
                    return (
                      <li key={p.key} className={cn("flex items-center gap-3 px-4 py-2.5", current && "bg-accent-soft/40")}>
                        <input
                          type="checkbox"
                          id={`p-${p.key}`}
                          className="size-4 shrink-0 accent-[var(--accent)]"
                          checked={!!current}
                          disabled={disabled}
                          onChange={(e) => setDraft((d) => ({ ...d, permissions: setGrant(d.permissions, p.key, e.target.checked ? (top ?? "own") : null) }))}
                        />
                        <label htmlFor={`p-${p.key}`} className="min-w-0 flex-1 text-[13px]" title={p.description}>
                          <span className="font-medium">{label(`perm.resource.${p.resource}`)}</span>
                          <span className="text-ink-muted"> · {label(`perm.action.${p.action}`)}</span>
                          {p.is_sensitive && (
                            <ShieldAlert className="ml-1.5 inline size-3.5 align-[-2px] text-saffron" aria-label={t("roles.sensitive")} />
                          )}
                        </label>
                        {current && (
                          <Select
                            aria-label={t("roles.scopeFor", { name: label(`perm.resource.${p.resource}`) })}
                            value={current}
                            disabled={readOnly}
                            onChange={(e) => setDraft((d) => ({ ...d, permissions: setGrant(d.permissions, p.key, e.target.value as Scope) }))}
                            className="h-8 w-36 shrink-0 text-[13px]"
                          >
                            {(allowed.includes(current) ? allowed : [...allowed, current]).map((s) => (
                              <option key={s} value={s}>
                                {t(`scope.${s}`)}
                              </option>
                            ))}
                          </Select>
                        )}
                      </li>
                    );
                  }),
                )}
              </ul>
            </section>
          ))}
          <p className="text-[12px] text-ink-subtle">{t("roles.scopeHelp")}</p>
        </form>
      )}
    </Dialog>
  );
}

export default function RolesPage() {
  const { t } = useI18n();
  const { api, active, can } = useCompany();
  const fetcher = useCallback(() => api<Role[]>("/api/v1/roles"), [api]);
  const { data, loading, error, reload } = useResource(active ? fetcher : null);
  const catalogFetcher = useCallback(() => api<{ data: PermissionDef[] }>("/api/v1/permissions"), [api]);
  const { data: catalog } = useResource(active ? catalogFetcher : null);
  const [editing, setEditing] = useState<string | null>(null);
  const [open, setOpen] = useState(false);
  const [deleting, setDeleting] = useState<Role | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<string>();

  const describe = (r: Role) =>
    r.template_key === "admin" || r.template_key === "manager" || r.template_key === "employee"
      ? t(`role.${r.template_key}.description`)
      : (r.description ?? "");

  const openEditor = (id: string | null) => {
    setEditing(id);
    setOpen(true);
  };

  const confirmDelete = async () => {
    if (!deleting) return;
    setDeleteBusy(true);
    setDeleteError(undefined);
    try {
      await api(`/api/v1/roles/${deleting.id}`, { method: "DELETE" });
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
        title={t("nav.roles")}
        description={t("roles.subtitle")}
        actions={
          can("company.roles.create") && (
            <Button variant="primary" onClick={() => openEditor(null)} disabled={!catalog}>
              <Plus className="size-4" aria-hidden />
              {t("roles.new")}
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
          <EmptyState icon={KeyRound} title={t("roles.empty")} />
        </Card>
      ) : (
        <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
          {data.map((r) => (
            <Card key={r.id} className="group relative flex flex-col p-5 transition-colors hover:border-border-strong">
              <div className="flex items-center gap-2">
                <h2 className="text-[15px] font-semibold">
                  <button type="button" onClick={() => openEditor(r.id)} disabled={!catalog} className="text-left after:absolute after:inset-0 after:content-[''] focus-visible:outline-none">
                    {roleLabel(r, t)}
                  </button>
                </h2>
                {r.is_system && (
                  <Badge>
                    <Lock className="size-3" aria-hidden />
                    {t("roles.system")}
                  </Badge>
                )}
                {!r.is_system && can("company.roles.delete") && r.assignable && (
                  <Button
                    variant="ghost"
                    size="icon"
                    className="relative z-10 -my-2 ml-auto opacity-100 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100"
                    onClick={() => setDeleting(r)}
                    aria-label={t("common.deleteItem", { name: r.name })}
                  >
                    <Trash2 className="size-4" />
                  </Button>
                )}
              </div>
              <p className="mt-1.5 flex-1 text-[13px] leading-5 text-ink-muted">{describe(r)}</p>
              <dl className="mt-5 grid grid-cols-2 gap-3 border-t border-border pt-4">
                <div>
                  <dt className="flex items-center gap-1 text-[11px] tracking-wide text-ink-subtle uppercase">
                    <Users className="size-3" aria-hidden />
                    {t("roles.members")}
                  </dt>
                  <dd className="mt-0.5 font-mono text-[18px] font-medium tabular-nums">{r.member_count}</dd>
                </div>
                <div>
                  <dt className="flex items-center gap-1 text-[11px] tracking-wide text-ink-subtle uppercase">
                    <KeyRound className="size-3" aria-hidden />
                    {t("roles.permissions")}
                  </dt>
                  <dd className="mt-0.5 font-mono text-[18px] font-medium tabular-nums">{r.permission_count}</dd>
                </div>
              </dl>
            </Card>
          ))}
        </div>
      )}
      <p className="mt-4 text-[12.5px] text-ink-subtle">{t("roles.ownerNote")}</p>
      {catalog && (
        <RoleEditor roleId={editing} open={open} onClose={() => setOpen(false)} onSaved={() => void reload()} catalog={catalog.data} />
      )}
      <ConfirmDialog
        open={!!deleting}
        onClose={() => {
          setDeleting(null);
          setDeleteError(undefined);
        }}
        onConfirm={() => void confirmDelete()}
        title={t("roles.deleteTitle", { name: deleting?.name ?? "" })}
        description={t("roles.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={deleteBusy}
        error={deleteError}
      />
    </>
  );
}
