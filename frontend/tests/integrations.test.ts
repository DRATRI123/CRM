import { describe, expect, it } from "vitest";

import type { ImportField } from "@/lib/api";
import { autoMap, eventGroups, maskKey, missingRequired, normalizeHeader, smsParts, toE164 } from "@/lib/integrations";

const field = (key: string, label: string, required = false, aliases: string[] = []): ImportField => ({
  key,
  label,
  required,
  aliases,
  field_type: null,
});

describe("import mapping", () => {
  const fields = [
    field("full_name", "Full name", true, ["name", "contact name"]),
    field("email", "Email", false, ["e-mail", "email address"]),
    field("phone", "Phone", false, ["mobile", "mobile number"]),
    field("custom.region", "Region", false, ["region"]),
  ];

  it("matches headers by key, label or alias, once each", () => {
    expect(normalizeHeader("  E-Mail_Address ")).toBe("e mail address");
    const m = autoMap(["Name", "E-mail", "Mobile Number", "Region", "Name", "Notes"], fields);
    expect(m).toEqual({ 0: "full_name", 1: "email", 2: "phone", 3: "custom.region" });
    expect(missingRequired(m, fields)).toEqual([]);
    expect(missingRequired({ 1: "email" }, fields).map((f) => f.key)).toEqual(["full_name"]);
  });
});

describe("webhook events", () => {
  it("groups by record type in order", () => {
    expect(eventGroups(["lead.created", "lead.updated", "task.completed"])).toEqual([
      { entity: "lead", events: ["lead.created", "lead.updated"] },
      { entity: "task", events: ["task.completed"] },
    ]);
  });
});

describe("messages", () => {
  it("counts SMS parts for Latin and Indian scripts", () => {
    expect(smsParts("")).toEqual({ parts: 0, unicode: false, length: 0 });
    expect(smsParts("a".repeat(160)).parts).toBe(1);
    expect(smsParts("a".repeat(161)).parts).toBe(2);
    expect(smsParts("€").length).toBe(2);
    const gu = smsParts("નમસ્તે, આપની એપોઇન્ટમેન્ટ કાલે સવારે ૧૦ વાગ્યે છે.");
    expect(gu.unicode).toBe(true);
    expect(gu.parts).toBe(1);
    expect(smsParts("न".repeat(71)).parts).toBe(2);
  });

  it("normalises international numbers", () => {
    expect(toE164("+91 98765-43210")).toBe("+919876543210");
    expect(toE164("98765 43210")).toBeNull();
    expect(toE164("+0123456")).toBeNull();
    expect(toE164("+91 98x")).toBeNull();
    expect(maskKey("abc123def0")).toBe("crm_abc123def0_••••••••");
  });
});
