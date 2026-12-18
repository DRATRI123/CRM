import { describe, expect, it } from "vitest";

import { ApiError } from "@/lib/api";
import { applyPatch, OfflineEngine, type OutboxEntry } from "@/lib/offline/engine";
import { fieldLabel, isCrmPath, showValue } from "@/lib/offline/format";
import { merge, normalize, resolve, same } from "@/lib/offline/merge";
import { customerListPath, leadListPath, taskListPath, timelinePath } from "@/lib/offline/paths";
import { memoryStore } from "@/lib/offline/store";

function fakeStorage() {
  const m = new Map<string, string>();
  return { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k) };
}

async function engine(enabled = true) {
  const e = new OfflineEngine(memoryStore(), "user-1", fakeStorage());
  if (enabled) await e.setEnabled(true);
  return e;
}

const network = () => new ApiError(0, "network", "Cannot reach the server");
const stale = () => new ApiError(409, "conflict", "This record was changed by someone else");

describe("merge", () => {
  it("treats empty, missing and equal numbers as the same value", () => {
    expect(same("", null)).toBe(true);
    expect(same(undefined, null)).toBe(true);
    expect(same("50000", "50000.00")).toBe(true);
    expect(same({ b: 1, a: "" }, { b: 1 })).toBe(true);
    expect(same(["a", "b"], ["b", "a"])).toBe(false);
    expect(normalize({ x: "", y: null })).toBeNull();
  });

  it("keeps my changes where the server did not move and theirs where I did not", () => {
    const base = { full_name: "Asha", phone: "+911", email: "a@x.test", version: 3 };
    const mine = { full_name: "Asha Vaidya", phone: "+911", email: "a@x.test", version: 3 };
    const theirs = { full_name: "Asha", phone: "+912", email: "a@x.test", version: 4 };
    const r = merge(base, mine, theirs);
    expect(r.conflicts).toEqual([]);
    expect(r.patch).toEqual({ full_name: "Asha Vaidya" });
  });

  it("reports a field both sides changed differently, and not one changed to the same value", () => {
    const r = merge({ phone: "+911", title: "" }, { phone: "+913", title: "CEO" }, { phone: "+912", title: "CEO" });
    expect(r.conflicts).toEqual([{ field: "phone", base: "+911", mine: "+913", theirs: "+912" }]);
    expect(r.patch).toEqual({});
  });

  it("merges custom fields key by key and sends the whole object", () => {
    const base = { custom: { region: "west", size: 5 } };
    const mine = { custom: { region: "north" } };
    const theirs = { custom: { region: "west", size: 9, tier: "gold" } };
    const r = merge(base, mine, theirs);
    expect(r.conflicts).toEqual([]);
    expect(r.patch).toEqual({ custom: { region: "north", size: 9, tier: "gold" } });

    const clash = merge(base, mine, { custom: { region: "south", size: 5 } });
    expect(clash.conflicts.map((c) => c.field)).toEqual(["custom.region"]);
    expect(resolve(clash, { custom: { region: "south", size: 5 } }, { "custom.region": "mine" })).toEqual({
      custom: { region: "north", size: 5 },
    });
    expect(resolve(clash, { custom: { region: "south", size: 5 } }, { "custom.region": "theirs" })).toEqual({
      custom: { region: "south", size: 5 },
    });
  });

  it("applies choices for top-level conflicts", () => {
    const r = merge({ phone: "1", tags: ["a"] }, { phone: "3", tags: ["a", "b"] }, { phone: "2", tags: ["c"] });
    expect(resolve(r, { phone: "2", tags: ["c"] }, { phone: "mine", tags: "theirs" })).toEqual({ phone: "3" });
  });
});

describe("applyPatch", () => {
  it("replaces values and merges objects", () => {
    expect(applyPatch({ a: 1, custom: { x: 1, y: 2 }, version: 2 }, { a: 2, custom: { y: 3 }, version: 2 })).toEqual({
      a: 2,
      custom: { x: 1, y: 3 },
      version: 2,
    });
  });
});

describe("offline engine", () => {
  it("keeps nothing until offline use is turned on, and forgets it when turned off", async () => {
    const e = await engine(false);
    await e.remember("co", "/api/v1/leads/1", { id: "1" });
    expect(await e.cached("co", "/api/v1/leads/1")).toBeUndefined();
    await e.setEnabled(true);
    await e.remember("co", "/api/v1/leads/1", { id: "1" });
    expect((await e.cached<{ id: string }>("co", "/api/v1/leads/1"))?.data.id).toBe("1");
    expect(await e.cached("other-co", "/api/v1/leads/1")).toBeUndefined();
    await e.setEnabled(false);
    await e.setEnabled(true);
    expect(await e.cached("co", "/api/v1/leads/1")).toBeUndefined();
  });

  it("shows a queued edit in the saved copy of the record", async () => {
    const e = await engine();
    await e.remember("co", "/api/v1/leads/1", { id: "1", full_name: "Asha", version: 1 });
    await e.enqueue({ company: "co", method: "PATCH", path: "/api/v1/leads/1", body: { full_name: "Asha V", version: 1 }, label: "edit" });
    expect((await e.cached<{ full_name: string; version: number }>("co", "/api/v1/leads/1"))?.data).toMatchObject({
      full_name: "Asha V",
      version: 1,
    });
  });

  it("sends in order with one idempotency key per change, and stops when the network is gone", async () => {
    const e = await engine();
    await e.enqueue({ company: "co", method: "POST", path: "/api/v1/leads", body: { full_name: "A" }, label: "a" });
    await e.enqueue({ company: "co", method: "POST", path: "/api/v1/crm/activities", body: { body: "n" }, label: "b" });
    await e.enqueue({ company: "co", method: "POST", path: "/api/v1/leads", body: { full_name: "C" }, label: "c" });
    const keys: string[] = [];
    let calls = 0;
    const r1 = await e.flush(
      async (entry) => {
        calls++;
        keys.push(entry.idempotencyKey);
        if (calls === 2) throw network();
      },
      async () => ({}),
    );
    expect(r1).toMatchObject({ sent: 1, offline: true });
    expect((await e.outbox()).map((x) => x.label)).toEqual(["b", "c"]);
    // The retried change reuses its key, so the server can recognise a repeat.
    const r2 = await e.flush(async (entry) => void keys.push(entry.idempotencyKey), async () => ({}));
    expect(r2).toMatchObject({ sent: 2, offline: false });
    expect(keys[1]).toBe(keys[2]);
    expect(await e.outbox()).toEqual([]);
    expect(await e.getMeta("lastSync")).toBeTruthy();
  });

  it("merges a stale edit automatically when the fields do not overlap", async () => {
    const e = await engine();
    const base = { id: "1", full_name: "Asha", phone: "+911", version: 1 };
    await e.enqueue({
      company: "co",
      method: "PATCH",
      path: "/api/v1/leads/1",
      body: { full_name: "Asha Vaidya", phone: "+911", version: 1 },
      label: "edit",
      base,
    });
    const firstKey = (await e.outbox())[0]!.idempotencyKey;
    const sent: OutboxEntry[] = [];
    const r = await e.flush(
      async (entry) => {
        sent.push(structuredClone(entry));
        if (entry.body!.version === 1) throw stale();
      },
      async () => ({ id: "1", full_name: "Asha", phone: "+912", version: 2 }),
    );
    expect(r).toMatchObject({ sent: 1, conflicts: 0 });
    expect(sent[1]!.body).toEqual({ full_name: "Asha Vaidya", version: 2 });
    expect(sent[1]!.idempotencyKey).not.toBe(firstKey);
  });

  it("holds a real conflict for a decision, holds later edits to the same record, and sends the rest", async () => {
    const e = await engine();
    const base = { id: "1", phone: "+911", version: 1 };
    await e.enqueue({ company: "co", method: "PATCH", path: "/api/v1/leads/1", body: { phone: "+913", version: 1 }, label: "first", base });
    await e.enqueue({ company: "co", method: "PATCH", path: "/api/v1/leads/1", body: { title: "CEO", version: 1 }, label: "second", base });
    await e.enqueue({ company: "co", method: "PATCH", path: "/api/v1/leads/2", body: { title: "CTO", version: 5 }, label: "other", base: { title: "" } });
    const server = { id: "1", phone: "+912", title: "", version: 2 };
    const sent: string[] = [];
    const r = await e.flush(
      async (entry) => {
        if (entry.path === "/api/v1/leads/1" && entry.body!.version === 1) throw stale();
        sent.push(entry.label);
      },
      async () => server,
    );
    expect(r).toMatchObject({ sent: 1, conflicts: 1 });
    expect(sent).toEqual(["other"]);
    const [first, second] = await e.outbox();
    expect(first).toMatchObject({ label: "first", status: "conflict" });
    expect(first!.conflict!.merge.conflicts).toEqual([{ field: "phone", base: "+911", mine: "+913", theirs: "+912" }]);
    expect(second).toMatchObject({ label: "second", status: "pending" });

    await e.resolveConflict(first!.id, { phone: "mine" });
    const bodies: unknown[] = [];
    const r2 = await e.flush(
      async (entry) => {
        if (entry.label === "second" && entry.body!.version === 1) throw stale();
        bodies.push(entry.body);
      },
      async () => ({ ...server, phone: "+913", version: 3 }),
    );
    expect(r2).toMatchObject({ sent: 2, conflicts: 0 });
    expect(bodies).toEqual([{ phone: "+913", version: 2 }, { title: "CEO", version: 3 }]);
  });

  it("marks refused changes as failed, can retry them, and drops edits the record already has", async () => {
    const e = await engine();
    await e.enqueue({ company: "co", method: "POST", path: "/api/v1/leads", body: { full_name: "" }, label: "bad" });
    const r = await e.flush(async () => {
      throw new ApiError(422, "validation_failed", "Name is required");
    }, async () => ({}));
    expect(r.failed).toBe(1);
    const [bad] = await e.outbox();
    expect(bad).toMatchObject({ status: "failed", error: "Name is required" });
    await e.retry(bad!.id);
    expect((await e.outbox())[0]!.status).toBe("pending");
    await e.discard(bad!.id);
    expect(await e.outbox()).toEqual([]);

    await e.enqueue({ company: "co", method: "PATCH", path: "/api/v1/leads/9", body: { title: "CEO", version: 1 }, label: "same", base: { title: "" } });
    const r2 = await e.flush(async () => {
      throw stale();
    }, async () => ({ title: "CEO", version: 2 }));
    expect(r2.sent).toBe(1);
    expect(await e.outbox()).toEqual([]);
  });

  it("keeps a server error for later without marking it failed", async () => {
    const e = await engine();
    await e.enqueue({ company: "co", method: "POST", path: "/api/v1/leads", body: {}, label: "x" });
    const r = await e.flush(async () => {
      throw new ApiError(503, "unavailable", "Down for maintenance");
    }, async () => ({}));
    expect(r).toMatchObject({ sent: 0, failed: 0 });
    expect((await e.outbox())[0]).toMatchObject({ status: "pending", attempts: 1 });
  });

  it("wipes everything for this person on sign-out", async () => {
    const e = await engine();
    await e.remember("co", "/x", 1);
    await e.saveProfile({ user: "me" });
    await e.enqueue({ company: "co", method: "POST", path: "/api/v1/leads", body: {}, label: "x" });
    await e.wipe();
    expect(e.enabled).toBe(false);
    expect(await e.outbox()).toEqual([]);
    await e.setEnabled(true);
    expect(await e.loadProfile()).toBeUndefined();
    expect(await e.cached("co", "/x")).toBeUndefined();
  });
});

describe("offline paths", () => {
  it("match what the list pages ask for by default", () => {
    expect(leadListPath({})).toBe("/api/v1/leads?status=open&sort=recent&page=1&per_page=25");
    expect(leadListPath({ view: "mine" })).toBe("/api/v1/leads?status=open&owner=me&sort=recent&page=1&per_page=25");
    expect(leadListPath({ view: "all", status: "" })).toBe("/api/v1/leads?status=all&sort=recent&page=1&per_page=25");
    expect(customerListPath({})).toBe("/api/v1/customers?status=active&sort=name&page=1&per_page=25");
    expect(taskListPath({ assignee: "me" })).toBe("/api/v1/tasks?assignee=me&status=open&sort=due&page=1&per_page=50");
    expect(timelinePath({ leadId: "L" })).toBe("/api/v1/crm/timeline?lead_id=L");
  });
});

describe("conflict display", () => {
  it("names fields and shows values plainly", () => {
    expect(fieldLabel("estimated_value")).toBe("Estimated value");
    expect(fieldLabel("custom.region")).toBe("Region");
    expect(showValue(null)).toBe("—");
    expect(showValue(["a", "b"])).toBe("a, b");
    expect(showValue({ city: "Surat", pin: "" })).toBe("City: Surat");
    expect(showValue(true)).toBe("✓");
  });
});

describe("conflict field labels", () => {
  it("uses the form's label for lead and customer fields", () => {
    const t = (k: string) => `T:${k}`;
    expect(isCrmPath("/api/v1/leads/abc")).toBe(true);
    expect(isCrmPath("/api/v1/tasks/abc")).toBe(false);
    expect(fieldLabel("title", t as never, true)).toBe("T:crm.field.title");
    expect(fieldLabel("title", t as never, false)).toBe("Title");
    expect(fieldLabel("custom.region", t as never, true)).toBe("Region");
  });
});
