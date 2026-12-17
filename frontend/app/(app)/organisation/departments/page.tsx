"use client";

import { useCallback, useMemo, useState, type FormEvent } from "react";
import { CornerDownRight, FolderPlus, Network, Pencil, Plus, Trash2 } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { Branch, Department } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { departmentTree, descendantIds } from "@/lib/org";
import { useResource } from "@/lib/use-resource";

type Target = { department: Department | null; parentId: string | null };

function DepartmentSheet({
  target,
  open,
  onClose,
  onSaved,
  departments,
  branches,
}: {
  target: Target;
  open: boolean;
  onClose: () => void;
  onSaved: () => void;
  departments: Department[];
  branches: Branch[];
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const d = target.department;
  const [form, setForm] = useState({ name: "", code: "", branch_id: "", parent_id: "" });
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [loadedFor, setLoadedFor] = useState<string | undefined>(undefined);

  const key = open ? `${d?.id ?? "new"}:${target.parentId ?? ""}` : undefined;
  if (key !== loadedFor) {
    setLoadedFor(key);
    setErrors({ fields: {} });
    const parent = departments.find((x) => x.id === target.parentId);
    setForm(
      d
        ? { name: d.name, code: d.code, branch_id: d.branch_id ?? "", parent_id: d.parent_id ?? "" }
        : { name: "", code: "", branch_id: parent?.branch_id ?? "", parent_id: target.parentId ?? "" },
    );
  }

  const blocked = useMemo(() => (d ? descendantIds(departments, d.id) : new Set<string>()), [d, departments]);
  const parents = departmentTree(departments).filter((x) => !blocked.has(x.id));

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    const body = { name: form.name, code: form.code, branch_id: form.branch_id || null, parent_id: form.parent_id || null };
    try {
      if (d) await api(`/api/v1/departments/${d.id}`, { method: "PATCH", body: { ...body, version: d.version } });
      else await api("/api/v1/departments", { method: "POST", body });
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
      title={d ? t("departments.edit") : t("departments.add")}
      description={t("departments.formHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="dept-form" variant="primary" loading={busy}>
            {d ? t("common.save") : t("departments.add")}
          </Button>
        </>
      }
    >
      <form id="dept-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-[1fr_140px]">
        {errors.form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        <Field label={t("org.field.name")} htmlFor="d-name" error={f("name", t("org.field.name"))}>
          <Input id="d-name" value={form.name} onChange={(e) => setForm((x) => ({ ...x, name: e.target.value }))} invalid={!!errors.fields.name} autoFocus />
        </Field>
        <Field label={t("org.field.code")} htmlFor="d-code" error={f("code", t("org.field.code"))}>
          <Input id="d-code" value={form.code} onChange={(e) => setForm((x) => ({ ...x, code: e.target.value.toUpperCase() }))} invalid={!!errors.fields.code} className="font-mono" placeholder="OPS" />
        </Field>
        <Field label={t("departments.parent")} htmlFor="d-parent" className="sm:col-span-2" error={f("parent_id", t("departments.parent"))}>
          <Select id="d-parent" value={form.parent_id} onChange={(e) => setForm((x) => ({ ...x, parent_id: e.target.value }))} invalid={!!errors.fields.parent_id}>
            <option value="">{t("departments.topLevel")}</option>
            {parents.map((p) => (
              <option key={p.id} value={p.id}>
                {"\u2003".repeat(p.depth)}
                {p.name}
              </option>
            ))}
          </Select>
        </Field>
        <Field label={t("org.field.branch")} htmlFor="d-branch" className="sm:col-span-2" hint={t("departments.branchHint")} error={f("branch_id", t("org.field.branch"))}>
          <Select id="d-branch" value={form.branch_id} onChange={(e) => setForm((x) => ({ ...x, branch_id: e.target.value }))} invalid={!!errors.fields.branch_id}>
            <option value="">{t("departments.companyWide")}</option>
            {branches.map((b) => (
              <option key={b.id} value={b.id}>
                {b.name}
              </option>
            ))}
          </Select>
        </Field>
      </form>
    </Dialog>
  );
}

export default function DepartmentsPage() {
  const { t } = useI18n();
  const { api, can, active } = useCompany();
  const fetcher = useCallback(
    async () => {
      const [departments, branches] = await Promise.all([
        api<Department[]>("/api/v1/departments"),
        can("company.branches.view") ? api<Branch[]>("/api/v1/branches") : Promise.resolve([] as Branch[]),
      ]);
      return { departments, branches };
    },
    [api, can],
  );
  const { data, loading, error, reload } = useResource(active ? fetcher : null);
  const [target, setTarget] = useState<Target>({ department: null, parentId: null });
  const [sheetOpen, setSheetOpen] = useState(false);
  const [deleting, setDeleting] = useState<Department | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<string>();

  const tree = useMemo(() => departmentTree(data?.departments ?? []), [data]);
  const canCreate = can("company.departments.create");
  const canEdit = can("company.departments.edit");
  const canDelete = can("company.departments.delete");

  const open = (department: Department | null, parentId: string | null = null) => {
    setTarget({ department, parentId });
    setSheetOpen(true);
  };

  const confirmDelete = async () => {
    if (!deleting) return;
    setDeleteBusy(true);
    setDeleteError(undefined);
    try {
      await api(`/api/v1/departments/${deleting.id}`, { method: "DELETE" });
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
        title={t("nav.departments")}
        description={t("departments.subtitle")}
        actions={
          canCreate && (
            <Button variant="primary" onClick={() => open(null)}>
              <Plus className="size-4" aria-hidden />
              {t("departments.add")}
            </Button>
          )
        }
      />
      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : (
        <Card className="overflow-hidden">
          {loading && !data ? (
            <SkeletonRows rows={4} />
          ) : tree.length === 0 ? (
            <EmptyState icon={Network} title={t("departments.empty")} description={t("departments.emptyHint")} />
          ) : (
            <ul className="divide-y divide-border">
              {tree.map((d) => (
                <li key={d.id} className="group flex items-center gap-3 px-4 py-3 hover:bg-surface-sunken/50 sm:px-5">
                  <div className="flex min-w-0 flex-1 items-center gap-2" style={{ paddingLeft: `${Math.min(d.depth, 6) * 22}px` }}>
                    {d.depth > 0 ? (
                      <CornerDownRight className="size-3.5 shrink-0 text-ink-subtle" aria-hidden />
                    ) : (
                      <span className="grid size-7 shrink-0 place-items-center rounded-md bg-accent-soft text-accent">
                        <Network className="size-3.5" aria-hidden />
                      </span>
                    )}
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="truncate text-[14px] font-medium">{d.name}</span>
                        <span className="hidden font-mono text-[11.5px] text-ink-subtle sm:inline">{d.code}</span>
                      </div>
                      <div className="mt-0.5 flex items-center gap-2 text-[12px] text-ink-muted">
                        <span>{t("departments.memberCount", { count: d.member_count })}</span>
                      </div>
                    </div>
                  </div>
                  <Badge tone={d.branch_name ? "neutral" : "accent"} className="hidden sm:inline-flex">
                    {d.branch_name ?? t("departments.companyWide")}
                  </Badge>
                  <div className="flex shrink-0 opacity-100 transition-opacity sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100">
                    {canCreate && (
                      <Button variant="ghost" size="icon" onClick={() => open(null, d.id)} aria-label={t("departments.addSub", { name: d.name })} title={t("departments.addSub", { name: d.name })}>
                        <FolderPlus className="size-4" />
                      </Button>
                    )}
                    {canEdit && (
                      <Button variant="ghost" size="icon" onClick={() => open(d)} aria-label={t("common.editItem", { name: d.name })}>
                        <Pencil className="size-4" />
                      </Button>
                    )}
                    {canDelete && (
                      <Button variant="ghost" size="icon" onClick={() => setDeleting(d)} aria-label={t("common.deleteItem", { name: d.name })}>
                        <Trash2 className="size-4" />
                      </Button>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          )}
        </Card>
      )}
      <DepartmentSheet
        target={target}
        open={sheetOpen}
        onClose={() => setSheetOpen(false)}
        onSaved={() => void reload()}
        departments={data?.departments ?? []}
        branches={data?.branches ?? []}
      />
      <ConfirmDialog
        open={!!deleting}
        onClose={() => {
          setDeleting(null);
          setDeleteError(undefined);
        }}
        onConfirm={() => void confirmDelete()}
        title={t("departments.deleteTitle", { name: deleting?.name ?? "" })}
        description={t("departments.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={deleteBusy}
        error={deleteError}
      />
    </>
  );
}
