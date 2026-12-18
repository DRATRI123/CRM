import type { DocumentItem, DocumentRecordType } from "@/lib/api";
import { intlLocale, type Locale } from "@/lib/i18n";

/** What the file picker offers; the API decides from the bytes anyway. */
export const ACCEPT =
  ".pdf,.png,.jpg,.jpeg,.gif,.webp,.doc,.docx,.xls,.xlsx,.ppt,.pptx,.odt,.ods,.odp,.csv,.txt,.md";

export const MAX_UPLOAD_BYTES = 25 * 1024 * 1024;

export function formatBytes(n: number, locale: Locale): string {
  const units = ["byte", "kilobyte", "megabyte", "gigabyte"] as const;
  let v = n;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return new Intl.NumberFormat(intlLocale[locale], {
    style: "unit",
    unit: units[i],
    unitDisplay: i === 0 ? "long" : "short",
    maximumFractionDigits: i === 0 ? 0 : v < 10 ? 1 : 0,
  }).format(v);
}

export type FileKind = "pdf" | "image" | "sheet" | "doc" | "slides" | "text" | "other";

export function fileKind(contentType: string | null | undefined): FileKind {
  const c = contentType ?? "";
  if (c === "application/pdf") return "pdf";
  if (c.startsWith("image/")) return "image";
  if (c.includes("spreadsheet") || c.includes("ms-excel") || c === "text/csv") return "sheet";
  if (c.includes("presentation") || c.includes("powerpoint")) return "slides";
  if (c.includes("word") || c.includes("opendocument.text")) return "doc";
  if (c.startsWith("text/")) return "text";
  return "other";
}

export type Expiry = "expired" | "soon" | "later" | "none";

/** `today` is YYYY-MM-DD in the company's time zone (or the browser's). */
export function expiryOf(expiresOn: string | null, today: string): Expiry {
  if (!expiresOn) return "none";
  if (expiresOn < today) return "expired";
  const days = daysBetween(today, expiresOn);
  return days <= 30 ? "soon" : "later";
}

export function daysBetween(from: string, to: string): number {
  return Math.round((Date.parse(`${to}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`)) / 86_400_000);
}

export function todayIso(d = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

/** A default title from a file name: without extension, separators as spaces. */
export function titleFromFile(name: string): string {
  const stem = name.replace(/\.[^.]+$/, "") || name;
  return stem.replace(/[_]+/g, " ").replace(/\s+/g, " ").trim().slice(0, 200);
}

/** Where a document's record lives in the app. */
export function recordHref(type: DocumentRecordType, id: string): string {
  switch (type) {
    case "lead":
      return `/crm/lead?id=${id}`;
    case "customer":
      return `/crm/customer?id=${id}`;
    case "opportunity":
      return `/sales/opportunity?id=${id}`;
    case "project":
      return `/work/project?id=${id}`;
    case "employee":
      return `/hr/employee?id=${id}`;
  }
}

export function sortByExpiry(items: DocumentItem[]): DocumentItem[] {
  return [...items].sort((a, b) => (a.expires_on ?? "9999") .localeCompare(b.expires_on ?? "9999"));
}
