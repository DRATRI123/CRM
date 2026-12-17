"use client";

import { useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import type { Member, ModuleDetail, RecordData, RecordDetail } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";

import { buildPatch, RecordForm, type Labels } from "./record-form";

/** New record in a side sheet. `initial` pre-fills values (e.g. a link back to the parent). */
export function RecordSheet({
  open,
  module,
  members,
  initial,
  initialLabels,
  onClose,
  onSaved,
}: {
  open: boolean;
  module: ModuleDetail;
  members: Member[];
  initial?: RecordData;
  initialLabels?: Labels;
  onClose: () => void;
  onSaved: (d: RecordDetail) => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [values, setValues] = useState<RecordData>({});
  const [labels, setLabels] = useState<Labels>({});
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setValues(initial ?? {});
    setLabels(initialLabels ?? {});
    setErrors({ fields: {} });
  }, [open, initial, initialLabels]);

  const save = async (e?: React.FormEvent) => {
    e?.preventDefault();
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const d = await api<RecordDetail>(`/api/v1/custom/modules/${module.key}/records`, {
        method: "POST",
        body: { data: buildPatch(module.fields, values) },
      });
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
      title={t("custom.record.new", { name: module.name })}
      description={module.description ?? undefined}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => void save()} loading={busy}>
            {t("custom.record.create")}
          </Button>
        </>
      }
    >
      <form onSubmit={save} noValidate className="space-y-4">
        {errors.form && <Alert tone="danger">{errors.form}</Alert>}
        <RecordForm
          module={module}
          values={values}
          onChange={(k, v) => setValues((p) => ({ ...p, [k]: v }))}
          errors={errors.fields}
          labels={labels}
          onLabel={(id, l) => setLabels((p) => ({ ...p, [id]: l }))}
          members={members}
          idPrefix="new"
        />
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
