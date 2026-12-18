import type { DeliveryStatus, ImportField } from "@/lib/api";
import type { BadgeTone } from "@/components/ui/badge";

/** Header text reduced for matching: lower case, single spaces, no punctuation. */
export function normalizeHeader(h: string): string {
  return h
    .normalize("NFKC")
    .toLowerCase()
    .replace(/[_\-./:]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

/**
 * Suggest a field for each column from its header (key, label or a known
 * alias). Each field is used once; the first matching column wins.
 */
export function autoMap(headers: string[], fields: ImportField[]): Record<number, string> {
  const out: Record<number, string> = {};
  const used = new Set<string>();
  const names = fields.map((f) => ({
    key: f.key,
    names: new Set([f.key, f.label, ...f.aliases].map(normalizeHeader)),
  }));
  headers.forEach((h, i) => {
    const n = normalizeHeader(h);
    if (!n) return;
    const hit = names.find((f) => !used.has(f.key) && f.names.has(n));
    if (hit) {
      out[i] = hit.key;
      used.add(hit.key);
    }
  });
  return out;
}

/** Required fields no column is mapped to. */
export function missingRequired(mapping: Record<number, string>, fields: ImportField[]): ImportField[] {
  const mapped = new Set(Object.values(mapping).filter(Boolean));
  return fields.filter((f) => f.required && !mapped.has(f.key));
}

/** `lead.created` … grouped by record type, in the server's order. */
export function eventGroups(events: string[]): { entity: string; events: string[] }[] {
  const groups: { entity: string; events: string[] }[] = [];
  for (const e of events) {
    const [entity = e] = e.split(".");
    let g = groups.find((x) => x.entity === entity);
    if (!g) {
      g = { entity, events: [] };
      groups.push(g);
    }
    g.events.push(e);
  }
  return groups;
}

// GSM 03.38 basic set and extension table (extension characters count twice).
const GSM = new Set(
  "@£$¥èéùìòÇ\nØø\rÅåΔ_ΦΓΛΩΠΨΣΘΞÆæßÉ !\"#¤%&'()*+,-./0123456789:;<=>?¡ABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÑÜ§¿abcdefghijklmnopqrstuvwxyzäöñüà",
);
const GSM_EXT = new Set("^{}\\[~]|€");

/** SMS parts a text needs: GSM-7 (160 / 153) or, for any other script, UCS-2 (70 / 67). */
export function smsParts(text: string): { parts: number; unicode: boolean; length: number } {
  if (!text) return { parts: 0, unicode: false, length: 0 };
  const chars = Array.from(text);
  const unicode = chars.some((c) => !GSM.has(c) && !GSM_EXT.has(c));
  if (unicode) {
    // UTF-16 code units, as carriers count them.
    const length = text.length;
    return { parts: length <= 70 ? 1 : Math.ceil(length / 67), unicode, length };
  }
  const length = chars.reduce((n, c) => n + (GSM_EXT.has(c) ? 2 : 1), 0);
  return { parts: length <= 160 ? 1 : Math.ceil(length / 153), unicode, length };
}

/** `+<country><number>` (the format providers need), or null. */
export function toE164(raw: string): string | null {
  const t = raw.trim();
  if (!t.startsWith("+")) return null;
  if (!/^[\d\s\-.()]+$/.test(t.slice(1))) return null;
  const digits = t.slice(1).replace(/\D/g, "");
  return digits.length >= 7 && digits.length <= 15 && !digits.startsWith("0") ? `+${digits}` : null;
}

export function deliveryTone(s: DeliveryStatus | null): BadgeTone {
  switch (s) {
    case "succeeded":
      return "success";
    case "failed":
      return "danger";
    case "pending":
    case "sending":
      return "warning";
    default:
      return "neutral";
  }
}

/** Save a downloaded blob under a file name. */
export function saveBlob(blob: Blob, name: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** Exact shape for showing a key that was just created. */
export function maskKey(prefix: string): string {
  return `crm_${prefix}_••••••••`;
}
