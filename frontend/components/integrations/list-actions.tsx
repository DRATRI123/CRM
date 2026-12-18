"use client";

import Link from "next/link";
import { useState } from "react";
import { Download, Upload } from "lucide-react";

import { Button, buttonClass } from "@/components/ui/button";
import type { ImportEntity } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { actionError } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { saveBlob } from "@/lib/integrations";

/** Import and Export CSV buttons for the lead and customer lists. */
export function ListTransferActions({
  entity,
  filters,
  onError,
}: {
  entity: ImportEntity;
  filters: { q?: string; status?: string; tag?: string };
  onError: (message: string) => void;
}) {
  const { t } = useI18n();
  const { api, can } = useCompany();
  const [busy, setBusy] = useState(false);
  const plural = entity === "lead" ? "leads" : "customers";
  const canExport = can(`crm.${plural}.export`);
  const canImport = can("crm.imports.create") && can(`crm.${plural}.create`);

  const exportCsv = async () => {
    setBusy(true);
    try {
      const blob = await api<Blob>(`/api/v1/${plural}/export${query(filters)}`, { responseType: "blob" });
      saveBlob(blob, `${plural}-${new Date().toISOString().slice(0, 10)}.csv`);
    } catch (e) {
      onError(actionError(e, t("int.exportFailed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {canImport && (
        <Link href={`/crm/import?entity=${entity}`} className={buttonClass("secondary")}>
          <Upload className="size-4" aria-hidden />
          <span className="hidden sm:inline">{t("int.import")}</span>
        </Link>
      )}
      {canExport && (
        <Button variant="secondary" onClick={() => void exportCsv()} disabled={busy} aria-label={t("int.exportCsv")}>
          <Download className="size-4" aria-hidden />
          <span className="hidden sm:inline">{t("int.exportCsv")}</span>
        </Button>
      )}
    </>
  );
}
