"use client";

import { useCallback, useState } from "react";
import Link from "next/link";
import { Download, File, FileImage, FileSpreadsheet, FileText, FileType2, Loader2, Paperclip, Presentation, Upload } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { SkeletonRows } from "@/components/ui/page";
import type { DocumentItem, DocumentPage, DocumentRecordType } from "@/lib/api";
import { saveBlob } from "@/lib/analytics";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { daysBetween, expiryOf, fileKind, formatBytes, todayIso, type FileKind } from "@/lib/documents";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";
import { recordDocumentsPath } from "@/lib/offline/paths";

import { UploadDialog } from "./upload-dialog";

const KIND_ICON: Record<FileKind, { icon: typeof File; tone: string }> = {
  pdf: { icon: FileType2, tone: "bg-danger-soft text-danger" },
  image: { icon: FileImage, tone: "bg-accent-soft text-accent" },
  sheet: { icon: FileSpreadsheet, tone: "bg-success-soft text-success" },
  doc: { icon: FileText, tone: "bg-info-soft text-info" },
  slides: { icon: Presentation, tone: "bg-warning-soft text-warning" },
  text: { icon: FileText, tone: "bg-surface-sunken text-ink-muted" },
  other: { icon: File, tone: "bg-surface-sunken text-ink-muted" },
};

export function FileIcon({ contentType, className }: { contentType: string | null | undefined; className?: string }) {
  const { icon: Icon, tone } = KIND_ICON[fileKind(contentType)];
  return (
    <span className={cn("grid size-9 shrink-0 place-items-center rounded-lg", tone, className)} aria-hidden>
      <Icon className="size-[18px]" />
    </span>
  );
}

export function ExpiryBadge({ expiresOn }: { expiresOn: string | null }) {
  const { t, formatDate } = useI18n();
  const today = todayIso();
  const state = expiryOf(expiresOn, today);
  if (state === "none" || !expiresOn) return null;
  const date = formatDate(new Date(`${expiresOn}T00:00:00`));
  if (state === "expired") return <Badge tone="danger">{t("doc.expiredOn", { date })}</Badge>;
  if (state === "soon") {
    const days = daysBetween(today, expiresOn);
    return <Badge tone="warning">{days === 0 ? t("doc.expiresToday") : t("doc.expiresIn", { n: days })}</Badge>;
  }
  return <span className="text-[12px] text-ink-subtle">{t("doc.expiresOn", { date })}</span>;
}

/** Download one version through the API (it needs the bearer token). */
export function useDownload() {
  const { api } = useCompany();
  const [busy, setBusy] = useState<string | null>(null);
  const download = useCallback(
    async (id: string, version: number, fileName: string) => {
      setBusy(`${id}:${version}`);
      try {
        const blob = await api<Blob>(`/api/v1/documents/${id}/versions/${version}/content`, { responseType: "blob" });
        saveBlob(blob, fileName);
      } finally {
        setBusy(null);
      }
    },
    [api],
  );
  return { download, busy };
}

export function DocumentRow({ d, showRecord = false }: { d: DocumentItem; showRecord?: boolean }) {
  const { t, locale, formatRelative } = useI18n();
  const { download, busy } = useDownload();
  return (
    <li className="flex items-center gap-3 px-4 py-3 sm:px-5">
      <FileIcon contentType={d.content_type} />
      <div className="min-w-0 flex-1">
        <Link href={`/documents/view?id=${d.id}`} className="block truncate text-[13.5px] font-medium hover:text-accent hover:underline">
          {d.title}
        </Link>
        <p className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-1 text-[12px] text-ink-subtle">
          {d.category && <span>{d.category}</span>}
          {d.size_bytes != null && <span>{formatBytes(d.size_bytes, locale)}</span>}
          {d.version > 1 && <span>{t("doc.versionN", { n: d.version })}</span>}
          {showRecord && d.record_type && <span>{t(`doc.record.${d.record_type}`)}</span>}
          <span>{t("doc.byWhen", { name: d.owner_name, when: formatRelative(new Date(d.updated_at)) })}</span>
          <ExpiryBadge expiresOn={d.expires_on} />
        </p>
      </div>
      {d.file_name && (
        <Button
          variant="ghost"
          size="icon"
          aria-label={t("doc.downloadItem", { name: d.title })}
          disabled={busy === `${d.id}:${d.version}`}
          onClick={() => void download(d.id, d.version, d.file_name!)}
        >
          {busy === `${d.id}:${d.version}` ? <Loader2 className="size-4 animate-spin" /> : <Download className="size-4" />}
        </Button>
      )}
    </li>
  );
}

/** The documents attached to one record, for record pages. */
export function RecordDocuments({ recordType, recordId, className }: { recordType: DocumentRecordType; recordId: string; className?: string }) {
  const { t } = useI18n();
  const { api, can } = useCompany();
  const [uploading, setUploading] = useState(false);
  const fetcher = useCallback(
    () => api<DocumentPage>(recordDocumentsPath(recordType, recordId)),
    [api, recordType, recordId],
  );
  const { data, error, reload } = useResource(can("documents.files.view") || recordType === "employee" ? fetcher : null);
  if (!can("documents.files.view") && recordType !== "employee") return null;
  return (
    <Card className={cn("overflow-hidden", className)}>
      <div className="flex items-center justify-between gap-2 border-b border-border px-5 py-3">
        <h2 className="flex items-center gap-2 text-[13px] font-semibold">
          <Paperclip className="size-3.5 text-ink-subtle" aria-hidden />
          {t("doc.heading")}
          {data && data.total > 0 && <span className="font-normal text-ink-subtle">{data.total}</span>}
        </h2>
        {data?.can_upload && (
          <Button variant="ghost" size="sm" onClick={() => setUploading(true)}>
            <Upload className="size-3.5" />
            {t("doc.upload")}
          </Button>
        )}
      </div>
      {error ? (
        <div className="p-4">
          <Alert tone="danger">{t("doc.loadFailed")}</Alert>
        </div>
      ) : !data ? (
        <SkeletonRows rows={2} />
      ) : data.items.length === 0 ? (
        <p className="px-5 py-6 text-center text-[13px] text-ink-subtle">{t("doc.noneOnRecord")}</p>
      ) : (
        <ul className="divide-y divide-border">
          {data.items.map((d) => (
            <DocumentRow key={d.id} d={d} />
          ))}
        </ul>
      )}
      <UploadDialog open={uploading} onClose={() => setUploading(false)} recordType={recordType} recordId={recordId} onUploaded={() => void reload()} />
    </Card>
  );
}
