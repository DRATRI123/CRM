import type { AssistantArtifact, Viz } from "@/lib/api";
import { isGrain } from "@/lib/analytics";

/*
 * Answers arrive as Markdown. They are parsed into a small tree and drawn as
 * React elements: no HTML is ever injected, links are shown as plain text
 * (an answer must not become a phishing vector), and only the subset the
 * assistant is asked to use is understood.
 */

export type Inline =
  | { t: "text"; v: string }
  | { t: "strong"; c: Inline[] }
  | { t: "em"; c: Inline[] }
  | { t: "code"; v: string };

export type Block =
  | { t: "h"; level: 1 | 2 | 3; c: Inline[] }
  | { t: "p"; c: Inline[] }
  | { t: "ul"; items: Inline[][] }
  | { t: "ol"; start: number; items: Inline[][] }
  | { t: "table"; head: Inline[][]; rows: Inline[][][]; align: ("left" | "right" | "center")[] }
  | { t: "code"; v: string }
  | { t: "quote"; c: Inline[] }
  | { t: "hr" };

export function parseInline(src: string): Inline[] {
  const out: Inline[] = [];
  let text = "";
  const flush = () => {
    if (text) out.push({ t: "text", v: text });
    text = "";
  };
  let i = 0;
  while (i < src.length) {
    const ch = src[i]!;
    if (ch === "\\" && i + 1 < src.length) {
      text += src[i + 1];
      i += 2;
      continue;
    }
    if (ch === "`") {
      const end = src.indexOf("`", i + 1);
      if (end > i) {
        flush();
        out.push({ t: "code", v: src.slice(i + 1, end) });
        i = end + 1;
        continue;
      }
    }
    if ((ch === "*" || ch === "_") && src[i + 1] === ch) {
      const end = src.indexOf(ch + ch, i + 2);
      if (end > i + 2) {
        flush();
        out.push({ t: "strong", c: parseInline(src.slice(i + 2, end)) });
        i = end + 2;
        continue;
      }
    }
    if (ch === "*" || ch === "_") {
      const prev = i > 0 ? src[i - 1]! : " ";
      const end = src.indexOf(ch, i + 1);
      // `_` inside words (snake_case) is not emphasis.
      if (end > i + 1 && src[i + 1] !== " " && (ch === "*" || /\W/.test(prev))) {
        flush();
        out.push({ t: "em", c: parseInline(src.slice(i + 1, end)) });
        i = end + 1;
        continue;
      }
    }
    if (ch === "[") {
      // [text](url) → text (the address is not made clickable).
      const m = /^\[([^\]]+)\]\(([^)\s]+)\)/.exec(src.slice(i));
      if (m) {
        text += m[1];
        i += m[0].length;
        continue;
      }
    }
    text += ch;
    i += 1;
  }
  flush();
  return out;
}

const cells = (row: string): string[] => {
  let r = row.trim();
  if (r.startsWith("|")) r = r.slice(1);
  if (r.endsWith("|")) r = r.slice(0, -1);
  return r.split("|").map((c) => c.trim());
};
const isDivider = (row: string) => /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$/.test(row);

export function parseMarkdown(src: string): Block[] {
  const lines = src.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i]!;
    if (!line.trim()) {
      i += 1;
      continue;
    }
    if (line.trim().startsWith("```")) {
      const body: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i]!.trim().startsWith("```")) body.push(lines[i++]!);
      i += 1;
      blocks.push({ t: "code", v: body.join("\n") });
      continue;
    }
    const h = /^(#{1,6})\s+(.*)$/.exec(line);
    if (h) {
      blocks.push({ t: "h", level: Math.min(3, h[1]!.length) as 1 | 2 | 3, c: parseInline(h[2]!.replace(/\s+#+\s*$/, "")) });
      i += 1;
      continue;
    }
    if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
      blocks.push({ t: "hr" });
      i += 1;
      continue;
    }
    if (line.includes("|") && i + 1 < lines.length && isDivider(lines[i + 1]!)) {
      const head = cells(line);
      const align = cells(lines[i + 1]!).map((c) => (c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : "left") as "left" | "right" | "center");
      i += 2;
      const rows: Inline[][][] = [];
      while (i < lines.length && lines[i]!.includes("|") && lines[i]!.trim()) {
        const r = cells(lines[i]!);
        rows.push(head.map((_, k) => parseInline(r[k] ?? "")));
        i += 1;
      }
      blocks.push({ t: "table", head: head.map(parseInline), rows, align: head.map((_, k) => align[k] ?? "left") });
      continue;
    }
    if (/^\s*[-*+]\s+/.test(line)) {
      const items: Inline[][] = [];
      while (i < lines.length && /^\s*[-*+]\s+/.test(lines[i]!)) {
        let item = lines[i]!.replace(/^\s*[-*+]\s+/, "");
        i += 1;
        while (i < lines.length && /^\s{2,}\S/.test(lines[i]!) && !/^\s*([-*+]|\d+[.)])\s+/.test(lines[i]!)) item += " " + lines[i++]!.trim();
        items.push(parseInline(item));
      }
      blocks.push({ t: "ul", items });
      continue;
    }
    const ol = /^\s*(\d+)[.)]\s+/.exec(line);
    if (ol) {
      const items: Inline[][] = [];
      while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i]!)) {
        let item = lines[i]!.replace(/^\s*\d+[.)]\s+/, "");
        i += 1;
        while (i < lines.length && /^\s{2,}\S/.test(lines[i]!) && !/^\s*([-*+]|\d+[.)])\s+/.test(lines[i]!)) item += " " + lines[i++]!.trim();
        items.push(parseInline(item));
      }
      blocks.push({ t: "ol", start: Number(ol[1]), items });
      continue;
    }
    if (/^\s*>/.test(line)) {
      const body: string[] = [];
      while (i < lines.length && /^\s*>/.test(lines[i]!)) body.push(lines[i++]!.replace(/^\s*>\s?/, ""));
      blocks.push({ t: "quote", c: parseInline(body.join(" ")) });
      continue;
    }
    const para: string[] = [line.trim()];
    i += 1;
    while (
      i < lines.length &&
      lines[i]!.trim() &&
      !/^(#{1,6}\s|\s*[-*+]\s|\s*\d+[.)]\s|\s*>|\s*```)/.test(lines[i]!) &&
      !(lines[i]!.includes("|") && i + 1 < lines.length && isDivider(lines[i + 1]!))
    ) {
      para.push(lines[i++]!.trim());
    }
    blocks.push({ t: "p", c: parseInline(para.join(" ")) });
  }
  return blocks;
}

/** How to draw an answer's chart. */
export function vizFor(a: AssistantArtifact): Viz {
  if (a.kind === "forecast") return "forecast";
  const g = a.result.group_by;
  if (!g) return "kpi";
  if (isGrain(g)) return a.result.points.length > 24 ? "line" : "column";
  return "bar";
}

/** A question and its answer as a Markdown document, for download. */
export function answerDocument(title: string, question: string, answer: string, when: Date, locale: string): string {
  const stamp = new Intl.DateTimeFormat(locale, { dateStyle: "long", timeStyle: "short" }).format(when);
  return `# ${title}\n\n_${stamp}_\n\n> ${question.replace(/\n/g, "\n> ")}\n\n${answer}\n`;
}

/** A file name from a title: letters, digits and dashes. */
export function fileStem(title: string): string {
  const stem = title
    .toLowerCase()
    .normalize("NFC")
    // Vowel signs (\p{M}) are part of words in Gujarati and Hindi.
    .replace(/[^\p{L}\p{M}\p{N}]+/gu, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 60);
  return stem || "answer";
}
