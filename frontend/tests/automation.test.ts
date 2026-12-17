import { describe, expect, it } from "vitest";

import type { WorkflowStep } from "@/lib/api";
import { defaultConfig, draftProblems, insertPlaceholder, insertStep, isOpen, moveStep, newStepId, recordHref, RECIPES, stepProblem, STEP_TYPES } from "@/lib/automation";

const step = (id: string, type: WorkflowStep["type"], config: Record<string, unknown> = {}): WorkflowStep => ({ id, type, config });

describe("automation helpers", () => {
  it("creates unique step ids", () => {
    const seq = [0.1, 0.1, 0.2];
    let i = 0;
    const rand = () => seq[i++]!;
    const first = newStepId([], rand);
    const second = newStepId([step(first, "wait")], rand);
    expect(second).not.toBe(first);
    expect(first).toMatch(/^s[0-9a-z]{5}$/);
  });

  it("inserts and moves steps", () => {
    const a = step("a", "wait");
    const b = step("b", "add_note");
    const c = step("c", "check");
    expect(insertStep([a, c], 1, b).map((s) => s.id)).toEqual(["a", "b", "c"]);
    expect(insertStep([a], 99, b).map((s) => s.id)).toEqual(["a", "b"]);
    expect(moveStep([a, b, c], 0, 1).map((s) => s.id)).toEqual(["b", "a", "c"]);
    expect(moveStep([a, b, c], 0, -1)).toEqual([a, b, c]);
  });

  it("default steps need only their free text before publishing", () => {
    for (const type of STEP_TYPES) {
      const s = step("x", type, defaultConfig(type, "lead"));
      const p = stepProblem(s);
      if (type === "create_task" || type === "wait" || type === "request_approval") expect(p).toBeNull();
      else expect(p).not.toBeNull();
    }
    expect(defaultConfig("create_task", "opportunity").title).toContain("{{title}}");
  });

  it("checks step settings", () => {
    expect(stepProblem(step("e", "send_email", { to: "someone@clinic.in", subject: "Hi", body: "Body" }))).toBeNull();
    expect(stepProblem(step("e", "send_email", { to: "not an address", subject: "Hi", body: "Body" }))).toBe("auto.problem.to");
    expect(stepProblem(step("e", "send_email", { to: "owner", subject: "", body: "Body" }))).toBe("auto.problem.message");
    expect(stepProblem(step("s", "set_fields", { values: { status: "contacted" } }))).toBeNull();
    expect(stepProblem(step("a", "assign_owner", { users: [] }))).toBe("auto.problem.users");
    expect(stepProblem(step("r", "request_approval", { approvers: [], title: "Discount" }))).toBe("auto.problem.approvers");
    expect(stepProblem(step("c", "check", { conditions: { mode: "all", rules: [{ field: "status", op: "eq", value: "new" }] } }))).toBeNull();
  });

  it("lists what blocks publishing", () => {
    expect(draftProblems({ trigger: { entity: "lead", event: "created" }, conditions: { mode: "all", rules: [] }, steps: [] })).toEqual([{ stepId: null, key: "auto.problem.noSteps" }]);
    const def = { trigger: { entity: "lead" as const, event: "created" }, conditions: { mode: "all" as const, rules: [] }, steps: [step("n", "add_note", { body: "" })] };
    expect(draftProblems(def)).toEqual([{ stepId: "n", key: "auto.problem.body" }]);
  });

  it("ships recipes that are ready to publish", () => {
    for (const r of RECIPES) expect(draftProblems(r.definition)).toEqual([]);
  });

  it("inserts placeholders and links records", () => {
    expect(insertPlaceholder("Call ", "full_name")).toBe("Call {{full_name}}");
    expect(insertPlaceholder("Hello !", "owner_name", 6)).toBe("Hello {{owner_name}}!");
    expect(recordHref("opportunity", "1")).toBe("/sales/opportunity?id=1");
    expect(isOpen("waiting")).toBe(true);
    expect(isOpen("failed")).toBe(false);
  });
});
