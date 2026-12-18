"use client";

import { Suspense, useCallback, useEffect, useId, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, Download, FileQuestion, History, Loader2, Pencil, Trash2, Upload } from "lucide-react";

import { ExpiryBadge, FileIcon, useDownload } from "@/components/documents/document-row";
import { DropZone, uploadError } from "@/components/documents/upload-dialog";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { ApiError, type DocumentDetail } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fileKind, formatBytes, recordHref } from "@/lib/documents";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

export default function DocumentViewPage() {
  return (
    <Suspense fallback={null}>
      <DocumentView />
    </Suspense>
  );
}

function DocumentView() {
  const { t, locale, formatDateTime } = useI18n();
  const { api } = useCompany();
  const router = useRouter();
  const id = useSearchParams().get("id") ?? "";
  const fetcher = useCallback(() => api<DocumentDetail>(`/api/v1/documents/${id}`), [api, id]);
  const { data: doc, error, setData } = useResource(id ? fetcher : null);
  const { download, busy } = useDownload();
  const [editing, setEditing] = useState(false);
  const [newVersion, setNewVersion] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);

  if (error) {
    const missing = error instanceof ApiError && error.status === 404;
    return (
      <Card>
        <EmptyState
          icon={FileQuestion}
          title={missing ? t("doc.notFound") : t("doc.loadFailed")}
          description={missing ? t("doc.notFoundHint") : undefined}
          action={
            <Link href="/documents" className="text-[13px] font-medium text-accent hover:underline">
              {t("doc.backToLibrary")}
            </Link>
          }
        />
      </Card>
    );
  }
  if (!doc) return <SkeletonRows rows={4} />;

  const back = doc.record_type && doc.record_id ? recordHref(doc.record_type, doc.record_id) : "/documents";
  const remove = async () => {
    setDeleteBusy(true);
    try {
      await api(`/api/v1/documents/${doc.id}`, { method: "DELETE" });
      router.push(back);
    } catch (e) {
      setDeleteError(e instanceof ApiError ? e.message : t("doc.deleteFailed"));
      setDeleteBusy(false);
    }
  };

  return (
    <>
      <PageHeader
        eyebrow={
          <Link href={back} className="inline-flex items-center gap-1 hover:text-ink">
            <ArrowLeft className="size-3.5" />
            {doc.record_label ? `${t(`doc.record.${doc.record_type!}`)} · ${doc.record_label}` : t("doc.libraryTitle")}
          </Link>
        }
        title={doc.title}
        description={doc.description ?? undefined}
        actions={
          <>
            {doc.can_edit && (
              <Button variant="secondary" onClick={() => setEditing(true)}>
                <Pencil className="size-4" />
                {t("common.edit")}
              </Button>
            )}
            {doc.can_edit && (
              <Button variant="secondary" onClick={() => setNewVersion(true)}>
                <Upload className="size-4" />
                {t("doc.newVersion")}
              </Button>
            )}
            {doc.file_name && (
              <Button variant="primary" disabled={!!busy} onClick={() => void download(doc.id, doc.version, doc.file_name!)}>
                {busy ? <Loader2 className="size-4 animate-spin" /> : <Download className="size-4" />}
                {t("doc.download")}
              </Button>
            )}
          </>
        }
      />
      <div className="grid gap-5 lg:grid-cols-[minmax(0,1.7fr)_minmax(0,1fr)]">
        <Preview doc={doc} />
        <div className="space-y-5">
          <Card className="p-5">
            <div className="mb-3 flex items-center gap-3">
              <FileIcon contentType={doc.content_type} />
              <div className="min-w-0">
                <p className="truncate text-[13.5px] font-medium">{doc.file_name}</p>
                <p className="text-[12px] text-ink-subtle">
                  {doc.size_bytes != null && formatBytes(doc.size_bytes, locale)} · {t("doc.versionN", { n: doc.version })}
                </p>
              </div>
            </div>
            <dl className="divide-y divide-border text-[13px]">
              <Meta label={t("doc.category")}>{doc.category ?? <span className="text-ink-subtle">—</span>}</Meta>
              <Meta label={t("doc.expires")}>{doc.expires_on ? <ExpiryBadge expiresOn={doc.expires_on} /> : <span className="text-ink-subtle">{t("doc.noExpiry")}</span>}</Meta>
              <Meta label={t("doc.uploadedBy")}>{doc.owner_name}</Meta>
              <Meta label={t("doc.updated")}>{formatDateTime(new Date(doc.updated_at))}</Meta>
            </dl>
          </Card>
          <Card className="overflow-hidden">
            <h2 className="flex items-center gap-2 border-b border-border px-5 py-3 text-[13px] font-semibold">
              <History className="size-3.5 text-ink-subtle" aria-hidden />
              {t("doc.versions")}
            </h2>
            <ol className="divide-y divide-border">
              {doc.versions.map((v) => (
                <li key={v.version} className="flex items-start gap-3 px-5 py-3">
                  <span className="mt-0.5 rounded bg-surface-sunken px-1.5 font-mono text-[11px] text-ink-muted">v{v.version}</span>
                  <div className="min-w-0 flex-1">
                    <p className="truncate text-[13px]">{v.file_name}</p>
                    {v.note && <p className="text-[12.5px] text-ink-muted">{v.note}</p>}
                    <p className="text-[11.5px] text-ink-subtle">
                      {v.uploaded_by_name} · {formatDateTime(new Date(v.created_at))} · {formatBytes(v.size_bytes, locale)}
                    </p>
                  </div>
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={t("doc.downloadVersion", { n: v.version })}
                    disabled={busy === `${doc.id}:${v.version}`}
                    onClick={() => void download(doc.id, v.version, v.file_name)}
                  >
                    <Download className="size-4" />
                  </Button>
                </li>
              ))}
            </ol>
          </Card>
          {doc.can_delete && (
            <Button variant="ghost" className="text-danger" onClick={() => setDeleting(true)}>
              <Trash2 className="size-4" />
              {t("doc.delete")}
            </Button>
          )}
        </div>
      </div>
      <EditDialog doc={doc} open={editing} onClose={() => setEditing(false)} onSaved={(d) => setData(() => d)} />
      <VersionDialog doc={doc} open={newVersion} onClose={() => setNewVersion(false)} onSaved={(d) => setData(() => d)} />
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        onConfirm={() => void remove()}
        title={t("doc.deleteTitle")}
        description={t("doc.deleteHint", { title: doc.title, n: doc.versions.length })}
        confirmLabel={t("doc.delete")}
        busy={deleteBusy}
        error={deleteError ?? undefined}
      />
    </>
  );
}

function Meta({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="grid grid-cols-[110px_1fr] gap-3 py-2">
      <dt className="text-ink-subtle">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  );
}

/** The current version, drawn from a blob URL (the file never gets a public address). */
function Preview({ doc }: { doc: DocumentDetail }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [url, setUrl] = useState<string | null>(null);
  const [text, setText] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const kind = fileKind(doc.content_type);

  useEffect(() => {
    if (!doc.previewable || !doc.version) return;
    let revoked: string | null = null;
    let cancelled = false;
    setFailed(false);
    setUrl(null);
    setText(null);
    api<Blob>(`/api/v1/documents/${doc.id}/versions/${doc.version}/content?inline=true`, { responseType: "blob" })
      .then(async (blob) => {
        if (cancelled) return;
        if (kind === "text" || kind === "sheet") {
          setText((await blob.text()).slice(0, 100_000));
        } else {
          // Only PDFs and raster images get here (the API decides the type
          // from the bytes), so the blob can never be a page with scripts.
          const type = kind === "pdf" ? "application/pdf" : kind === "image" ? (doc.content_type ?? "image/png") : "application/octet-stream";
          revoked = URL.createObjectURL(new Blob([blob], { type }));
          setUrl(revoked);
        }
      })
      .catch(() => !cancelled && setFailed(true));
    return () => {
      cancelled = true;
      if (revoked) URL.revokeObjectURL(revoked);
    };
  }, [api, doc.id, doc.version, doc.previewable, doc.content_type, kind]);

  const frame = "min-h-[420px] overflow-hidden rounded-xl border border-border bg-surface-sunken";
  if (!doc.previewable || failed) {
    return (
      <div className={`${frame} grid place-items-center p-8`}>
        <div className="text-center">
          <FileIcon contentType={doc.content_type} className="mx-auto mb-3 size-12" />
          <p className="text-[13.5px] font-medium">{failed ? t("doc.previewFailed") : t("doc.noPreview")}</p>
          <p className="mt-1 text-[12.5px] text-ink-muted">{t("doc.noPreviewHint")}</p>
        </div>
      </div>
    );
  }
  if (!url && text === null) return <div className={`${frame} animate-pulse`} aria-busy="true" aria-label={t("common.loading")} />;
  if (text !== null) {
    return <pre className={`${frame} max-h-[70dvh] overflow-auto p-4 font-mono text-[12.5px] leading-5 whitespace-pre-wrap`}>{text}</pre>;
  }
  if (kind === "image") {
    // eslint-disable-next-line @next/next/no-img-element
    return <div className={`${frame} grid place-items-center p-3`}><img src={url!} alt={doc.title} className="max-h-[70dvh] max-w-full rounded-md object-contain" /></div>;
  }
  return <iframe src={url!} title={doc.title} className={`${frame} h-[75dvh] w-full`} />;
}

function EditDialog({ doc, open, onClose, onSaved }: { doc: DocumentDetail; open: boolean; onClose: () => void; onSaved: (d: DocumentDetail) => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const ids = useId();
  const [title, setTitle] = useState(doc.title);
  const [category, setCategory] = useState(doc.category ?? "");
  const [expires, setExpires] = useState(doc.expires_on ?? "");
  const [description, setDescription] = useState(doc.description ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setTitle(doc.title);
    setCategory(doc.category ?? "");
    setExpires(doc.expires_on ?? "");
    setDescription(doc.description ?? "");
    setError(null);
  }, [open, doc]);

  const save = async () => {
    setBusy(true);
    try {
      const d = await api<DocumentDetail>(`/api/v1/documents/${doc.id}`, {
        method: "PATCH",
        body: { title, category: category.trim() || null, expires_on: expires || null, description: description.trim() || null },
      });
      onSaved(d);
      onClose();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : t("doc.saveFailed"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("doc.editTitle")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" disabled={busy || !title.trim()} onClick={() => void save()}>
            {busy && <Loader2 className="size-4 animate-spin" />}
            {t("common.save")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        {error && <Alert tone="danger">{error}</Alert>}
        <Field label={t("doc.title")} htmlFor={`${ids}-t`}>
          <Input id={`${ids}-t`} value={title} maxLength={200} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("doc.category")} htmlFor={`${ids}-c`} hint={t("doc.optional")}>
            <Input id={`${ids}-c`} value={category} maxLength={60} onChange={(e) => setCategory(e.target.value)} />
          </Field>
          <Field label={t("doc.expires")} htmlFor={`${ids}-e`} hint={t("doc.expiresHint")}>
            <Input id={`${ids}-e`} type="date" value={expires} onChange={(e) => setExpires(e.target.value)} />
          </Field>
        </div>
        <Field label={t("doc.description")} htmlFor={`${ids}-d`} hint={t("doc.optional")}>
          <textarea
            id={`${ids}-d`}
            value={description}
            maxLength={2000}
            rows={3}
            onChange={(e) => setDescription(e.target.value)}
            className="w-full rounded-md border border-border-strong bg-surface-raised px-3 py-2 text-[13.5px] outline-none focus:border-accent focus:ring-2 focus:ring-accent/20"
          />
        </Field>
      </div>
    </Dialog>
  );
}

function VersionDialog({ doc, open, onClose, onSaved }: { doc: DocumentDetail; open: boolean; onClose: () => void; onSaved: (d: DocumentDetail) => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const ids = useId();
  const [file, setFile] = useState<File | null>(null);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setFile(null);
    setNote("");
    setError(null);
  }, [open]);

  const save = async () => {
    if (!file) return;
    setBusy(true);
    try {
      const q = note.trim() ? `?note=${encodeURIComponent(note.trim())}` : "";
      const d = await api<DocumentDetail>(`/api/v1/documents/${doc.id}/versions${q}`, { method: "POST", file });
      onSaved(d);
      onClose();
    } catch (e) {
      setError(uploadError(e, t));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("doc.newVersion")}
      description={t("doc.newVersionHint", { n: doc.version + 1 })}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" disabled={busy || !file} onClick={() => void save()}>
            {busy && <Loader2 className="size-4 animate-spin" />}
            {t("doc.upload")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        {error && <Alert tone="danger">{error}</Alert>}
        <DropZone file={file} onFile={setFile} />
        <Field label={t("doc.versionNote")} htmlFor={`${ids}-n`} hint={t("doc.optional")}>
          <Input id={`${ids}-n`} value={note} maxLength={500} onChange={(e) => setNote(e.target.value)} placeholder={t("doc.versionNotePlaceholder")} />
        </Field>
      </div>
    </Dialog>
  );
}
