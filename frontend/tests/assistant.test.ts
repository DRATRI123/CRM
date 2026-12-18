import { describe, expect, it } from "vitest";

import type { AssistantArtifact, QueryResult, Spec } from "@/lib/api";
import { answerDocument, fileStem, parseInline, parseMarkdown, vizFor } from "@/lib/assistant";

describe("parseInline", () => {
  it("reads bold, italics and code", () => {
    expect(parseInline("**₹4,20,000** in *March* via `web`")).toEqual([
      { t: "strong", c: [{ t: "text", v: "₹4,20,000" }] },
      { t: "text", v: " in " },
      { t: "em", c: [{ t: "text", v: "March" }] },
      { t: "text", v: " via " },
      { t: "code", v: "web" },
    ]);
  });

  it("never turns links into anything but their text", () => {
    expect(parseInline("see [the report](https://evil.example/login) now")).toEqual([{ t: "text", v: "see the report now" }]);
  });

  it("leaves snake_case and stray markers alone", () => {
    expect(parseInline("lead_source is 5 * 3")).toEqual([{ t: "text", v: "lead_source is 5 * 3" }]);
    expect(parseInline("\\*not em\\*")).toEqual([{ t: "text", v: "*not em*" }]);
  });

  it("keeps raw HTML as text", () => {
    expect(parseInline("<img src=x onerror=alert(1)>")).toEqual([{ t: "text", v: "<img src=x onerror=alert(1)>" }]);
  });
});

describe("parseMarkdown", () => {
  it("reads headings, lists, tables and paragraphs", () => {
    const md = ["## Summary", "", "Orders rose.", "Mostly from web.", "", "- one", "- two", "  continued", "", "3. third", "4. fourth", "", "| Source | Leads |", "|---|--:|", "| Web | 12 |", "| Walk-in | 4 |", "", "---", "> note"].join("\n");
    const blocks = parseMarkdown(md);
    expect(blocks.map((b) => b.t)).toEqual(["h", "p", "ul", "ol", "table", "hr", "quote"]);
    expect(blocks[1]).toEqual({ t: "p", c: [{ t: "text", v: "Orders rose. Mostly from web." }] });
    expect(blocks[2]).toEqual({ t: "ul", items: [[{ t: "text", v: "one" }], [{ t: "text", v: "two continued" }]] });
    expect(blocks[3]).toMatchObject({ t: "ol", start: 3 });
    const table = blocks[4];
    expect(table).toMatchObject({ t: "table", align: ["left", "right"] });
    if (table?.t === "table") expect(table.rows).toHaveLength(2);
  });

  it("keeps code blocks verbatim", () => {
    expect(parseMarkdown("```\n**x**\n```")).toEqual([{ t: "code", v: "**x**" }]);
  });

  it("caps heading depth and handles Windows line ends", () => {
    expect(parseMarkdown("#### Deep\r\ntext")).toEqual([
      { t: "h", level: 3, c: [{ t: "text", v: "Deep" }] },
      { t: "p", c: [{ t: "text", v: "text" }] },
    ]);
  });
});

const spec = { source: "orders", measure: "count" } as unknown as Spec;
const result = (group_by: string | null, n: number): QueryResult => ({ group_by, points: Array.from({ length: n }, () => ({})) }) as unknown as QueryResult;
const metric = (group_by: string | null, n = 3): AssistantArtifact => ({ kind: "metric", title: null, spec, result: result(group_by, n) });

describe("vizFor", () => {
  it("picks a chart that fits the result", () => {
    expect(vizFor(metric(null))).toBe("kpi");
    expect(vizFor(metric("month", 12))).toBe("column");
    expect(vizFor(metric("day", 90))).toBe("line");
    expect(vizFor(metric("source"))).toBe("bar");
    expect(vizFor({ kind: "forecast", title: null, spec, result: {} as never })).toBe("forecast");
  });
});

describe("downloads", () => {
  it("names files from titles in any script", () => {
    expect(fileStem("Sales report: March 2026!")).toBe("sales-report-march-2026");
    expect(fileStem("વેચાણ અહેવાલ")).toBe("વેચાણ-અહેવાલ");
    expect(fileStem("???")).toBe("answer");
  });

  it("writes the question and answer as a document", () => {
    const doc = answerDocument("Leads", "How many?\nBy source", "**12** leads.", new Date("2026-03-01T10:00:00Z"), "en-IN");
    expect(doc.startsWith("# Leads\n\n_")).toBe(true);
    expect(doc).toContain("> How many?\n> By source");
    expect(doc.trimEnd().endsWith("**12** leads.")).toBe(true);
  });
});
