import { describe, expect, it } from "vitest";

import { daysBetween, expiryOf, fileKind, formatBytes, recordHref, titleFromFile } from "@/lib/documents";
import { safeLink } from "@/lib/notifications";

describe("documents", () => {
  it("reads file kinds from content types", () => {
    expect(fileKind("application/pdf")).toBe("pdf");
    expect(fileKind("image/webp")).toBe("image");
    expect(fileKind("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")).toBe("sheet");
    expect(fileKind("text/csv")).toBe("sheet");
    expect(fileKind("application/msword")).toBe("doc");
    expect(fileKind("application/vnd.ms-powerpoint")).toBe("slides");
    expect(fileKind("text/plain")).toBe("text");
    expect(fileKind(null)).toBe("other");
  });

  it("knows when a document expires", () => {
    expect(expiryOf(null, "2026-12-18")).toBe("none");
    expect(expiryOf("2026-12-17", "2026-12-18")).toBe("expired");
    expect(expiryOf("2026-12-18", "2026-12-18")).toBe("soon");
    expect(expiryOf("2027-01-17", "2026-12-18")).toBe("soon");
    expect(expiryOf("2027-01-18", "2026-12-18")).toBe("later");
    expect(daysBetween("2026-12-18", "2027-01-01")).toBe(14);
    // Across a daylight-saving change the count stays whole.
    expect(daysBetween("2026-03-07", "2026-03-09")).toBe(2);
  });

  it("formats sizes and titles", () => {
    expect(formatBytes(512, "en")).toBe("512 bytes");
    expect(formatBytes(1536, "en")).toBe("1.5 kB");
    expect(formatBytes(25 * 1024 * 1024, "en")).toBe("25 MB");
    expect(titleFromFile("GST_certificate_2026.pdf")).toBe("GST certificate 2026");
    expect(titleFromFile(".env")).toBe(".env");
    expect(titleFromFile("આયુર્વેદ નોંધ.docx")).toBe("આયુર્વેદ નોંધ");
  });

  it("links records", () => {
    expect(recordHref("employee", "m1")).toBe("/hr/employee?id=m1");
    expect(recordHref("opportunity", "o1")).toBe("/sales/opportunity?id=o1");
  });
});

describe("notification links", () => {
  it("follows only in-app paths", () => {
    expect(safeLink("/work/task?id=1")).toBe("/work/task?id=1");
    expect(safeLink("//evil.example/x")).toBeNull();
    expect(safeLink("https://evil.example")).toBeNull();
    expect(safeLink("/\\evil.example")).toBeNull();
    expect(safeLink("javascript:alert(1)")).toBeNull();
    expect(safeLink(null)).toBeNull();
  });
});
