import { describe, expect, it } from "vitest";

import { safeNext } from "@/lib/auth";
import { relativeTime } from "@/lib/i18n";
import { activeHref } from "@/lib/navigation";
import { describeUserAgent } from "@/lib/ua";
import { toFormErrors } from "@/lib/form";
import { ApiError } from "@/lib/api";

describe("safeNext", () => {
  it("only allows same-origin relative paths", () => {
    expect(safeNext("/account/security")).toBe("/account/security");
    for (const bad of [null, "", "https://evil.example", "//evil.example", "/\\evil.example", "javascript:alert(1)"])
      expect(safeNext(bad)).toBe("/");
  });
});

describe("describeUserAgent", () => {
  it("names common browsers and platforms", () => {
    expect(describeUserAgent("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 Version/17.0 Safari/605.1.15")).toBe("Safari on macOS");
    expect(describeUserAgent("Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/120.0 Mobile Safari/537.36")).toBe("Chrome on Android");
    expect(describeUserAgent("Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 Chrome/120 Safari/537.36 Edg/120")).toBe("Edge on Windows");
    expect(describeUserAgent(null)).toBeNull();
  });
});

describe("activeHref", () => {
  it("prefers the longest matching nav entry", () => {
    expect(activeHref("/account/security")).toBe("/account/security");
    expect(activeHref("/account")).toBe("/account");
    expect(activeHref("/")).toBe("/");
    expect(activeHref("/design")).toBe("/design");
    expect(activeHref("/crm/lead")).toBe("/crm/leads");
    expect(activeHref("/crm/customer/")).toBe("/crm/customers");
    expect(activeHref("/crm")).toBe("/crm");
    expect(activeHref("/sales/quote")).toBe("/sales/quotes");
    expect(activeHref("/sales/opportunity")).toBe("/sales/pipeline");
    expect(activeHref("/sales/settings")).toBe("/sales/settings");
    expect(activeHref("/work/task")).toBe("/work/tasks");
    expect(activeHref("/work/project")).toBe("/work/projects");
    expect(activeHref("/work")).toBe("/work");
    expect(activeHref("/work/time")).toBe("/work/time");
    expect(activeHref("/modules/record")).toBe("/modules");
    expect(activeHref("/modules/build")).toBe("/modules");
    expect(activeHref("/modules/records")).toBe("/modules");
  });
});

describe("relativeTime", () => {
  it("formats recent times", () => {
    const now = new Date("2026-01-01T12:00:00Z");
    expect(relativeTime("en", new Date("2026-01-01T11:57:00Z"), now)).toBe("3 minutes ago");
    expect(relativeTime("en", new Date("2026-01-01T11:59:50Z"), now)).toBe("now");
  });
});

describe("toFormErrors", () => {
  it("maps validation details to fields", () => {
    const e = new ApiError(422, "validation_failed", "validation failed", "r", { password: "is too common" });
    expect(toFormErrors(e)).toEqual({ fields: { password: "is too common" } });
  });
  it("uses the server message otherwise", () => {
    expect(toFormErrors(new ApiError(401, "unauthenticated", "invalid email or password")).form).toBe("invalid email or password");
  });
});
