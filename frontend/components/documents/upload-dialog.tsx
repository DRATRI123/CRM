"use client";

import { useEffect, useId, useRef, useState } from "react";
import { FileUp, Loader2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { ApiError, type DocumentDetail, type DocumentRecordType } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { ACCEPT, MAX_UPLOAD_BYTES, formatBytes, titleFromFile } from "@/lib/documents";
import { useI18n } from "@/lib/i18n";

/** A drop zone that is also a button for the file picker. */
export function DropZone({
  file,
  onFile,
  compact = false,
  accept = ACCEPT,
  hint,
}: {
  file: File | null;
  onFile: (f: File) => void;
  compact?: boolean;
  accept?: string;
  hint?: string;
}) {
  const { t, locale } = useI18n();
  const input = useRef<HTMLInputElement>(null);
  const [over, setOver] = useState(false);
  return (
    <div
      onDragOver={(e) => {
        e.preventDefault();
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setOver(false);
        const f = e.dataTransfer.files[0];
        if (f) onFile(f);
      }}
      className={cn(
        "flex flex-col items-center justify-center rounded-lg border border-dashed text-center transition-colors",
        compact ? "px-4 py-4" : "px-4 py-7",
        over ? "border-accent bg-accent-soft/40" : "border-border-strong bg-surface-sunken/50",
      )}
    >
      <FileUp className="mb-2 size-5 text-ink-subtle" aria-hidden />
      {file ? (
        <p className="max-w-full truncate text-[13.5px] font-medium">
          {file.name} <span className="font-normal text-ink-subtle">· {formatBytes(file.size, locale)}</span>
        </p>
      ) : (
        <p className="text-[13.5px] text-ink-muted">{t("doc.dropHint")}</p>
      )}
      <Button type="button" variant="secondary" size="sm" className="mt-3" onClick={() => input.current?.click()}>
        {file ? t("doc.chooseOther") : t("doc.choose")}
      </Button>
      <input
        ref={input}
        type="file"
        accept={accept}
        className="sr-only"
        tabIndex={-1}
        aria-label={t("doc.choose")}
        onChange={(e) => {
          const f = e.target.files?.[0];
          if (f) onFile(f);
          e.target.value = "";
        }}
      />
      <p className="mt-2 text-[11.5px] text-ink-subtle">{hint ?? t("doc.typesHint", { size: formatBytes(MAX_UPLOAD_BYTES, locale) })}</p>
    </div>
  );
}

export function uploadError(e: unknown, t: ReturnType<typeof useI18n>["t"]): string {
  if (e instanceof ApiError) {
    const file = (e.details as Record<string, unknown> | undefined)?.file;
    if (typeof file === "string") return file;
    if (e.status === 413) return t("doc.tooLarge");
    return e.message;
  }
  return t("doc.uploadFailed");
}

/** Upload a new document, to the library or to one record. */
export function UploadDialog({
  open,
  onClose,
  recordType,
  recordId,
  onUploaded,
}: {
  open: boolean;
  onClose: () => void;
  recordType?: DocumentRecordType;
  recordId?: string;
  onUploaded: (d: DocumentDetail) => void;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const ids = useId();
  const [file, setFile] = useState<File | null>(null);
  const [title, setTitle] = useState("");
  const [category, setCategory] = useState("");
  const [expires, setExpires] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [categories, setCategories] = useState<string[]>([]);
  const library = !recordType;

  useEffect(() => {
    if (!open) return;
    setFile(null);
    setTitle("");
    setCategory("");
    setExpires("");
    setDescription("");
    setError(null);
    if (library) api<string[]>("/api/v1/documents/categories").then(setCategories, () => setCategories([]));
  }, [open, library, api]);

  const pick = (f: File) => {
    setError(f.size > MAX_UPLOAD_BYTES ? t("doc.tooLarge") : null);
    setFile(f);
    if (!title) setTitle(titleFromFile(f.name));
  };

  const submit = async () => {
    if (!file) {
      setError(t("doc.pickFile"));
      return;
    }
    setBusy(true);
    setError(null);
    const q = new URLSearchParams();
    if (title.trim()) q.set("title", title.trim());
    if (category.trim()) q.set("category", category.trim());
    if (expires) q.set("expires_on", expires);
    if (description.trim()) q.set("description", description.trim());
    if (recordType && recordId) {
      q.set("record_type", recordType);
      q.set("record_id", recordId);
    }
    try {
      const d = await api<DocumentDetail>(`/api/v1/documents?${q}`, { method: "POST", file });
      onUploaded(d);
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
      title={t("doc.uploadTitle")}
      description={library ? t("doc.uploadLibraryHint") : t("doc.uploadRecordHint")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => void submit()} disabled={busy || !file}>
            {busy && <Loader2 className="size-4 animate-spin" />}
            {t("doc.upload")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        {error && <Alert tone="danger">{error}</Alert>}
        <DropZone file={file} onFile={pick} />
        <Field label={t("doc.title")} htmlFor={`${ids}-title`}>
          <Input id={`${ids}-title`} value={title} maxLength={200} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label={t("doc.category")} htmlFor={`${ids}-cat`} hint={t("doc.optional")}>
            <Input id={`${ids}-cat`} value={category} maxLength={60} list={`${ids}-cats`} onChange={(e) => setCategory(e.target.value)} />
            <datalist id={`${ids}-cats`}>
              {categories.map((c) => (
                <option key={c} value={c} />
              ))}
            </datalist>
          </Field>
          <Field label={t("doc.expires")} htmlFor={`${ids}-exp`} hint={t("doc.expiresHint")}>
            <Input id={`${ids}-exp`} type="date" value={expires} onChange={(e) => setExpires(e.target.value)} />
          </Field>
        </div>
        <Field label={t("doc.description")} htmlFor={`${ids}-desc`} hint={t("doc.optional")}>
          <textarea
            id={`${ids}-desc`}
            value={description}
            maxLength={2000}
            rows={2}
            onChange={(e) => setDescription(e.target.value)}
            className="w-full rounded-md border border-border-strong bg-surface-raised px-3 py-2 text-[13.5px] outline-none focus:border-accent focus:ring-2 focus:ring-accent/20"
          />
        </Field>
      </div>
    </Dialog>
  );
}
