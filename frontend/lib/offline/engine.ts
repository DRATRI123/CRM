/**
 * Offline support for one signed-in person on this device:
 *
 * - a cache of API reads, used when the server cannot be reached;
 * - an outbox of writes made while offline, sent in order once the server is
 *   back, each with its own Idempotency-Key so a retry never acts twice;
 * - three-way merging when a queued edit meets a newer version of the record.
 *
 * Nothing is kept unless the person turns offline use on for this device, and
 * signing out removes it all.
 */

import { ApiError } from "../api";
import { merge, resolve, type Json, type MergeResult } from "./merge";
import type { KV } from "./store";

export type WriteMethod = "POST" | "PUT" | "PATCH" | "DELETE";

export type OutboxEntry = {
  id: string;
  company: string;
  method: WriteMethod;
  path: string;
  body?: Record<string, unknown>;
  /** What the person did, for the list of changes waiting to sync. */
  label: string;
  /** For edits: the record as the person saw it when they changed it. */
  base?: Record<string, unknown>;
  idempotencyKey: string;
  createdAt: string;
  /** Strictly increasing per device: the order changes are sent in. */
  seq: number;
  status: "pending" | "conflict" | "failed";
  attempts: number;
  error?: string;
  conflict?: { theirs: Record<string, unknown>; merge: MergeResult };
};

export type SyncResult = { sent: number; conflicts: number; failed: number; offline: boolean };

export type Sender = (entry: OutboxEntry) => Promise<unknown>;
export type Fetcher = (entry: OutboxEntry) => Promise<Record<string, unknown>>;

const CACHE_LIMIT = 1500;
const ENABLED_KEY = (user: string) => `crm.offline.${user}`;
export const LAST_USER_KEY = "crm.offline.last-user";

function uuid(): string {
  return typeof crypto !== "undefined" && "randomUUID" in crypto
    ? crypto.randomUUID()
    : `${Date.now().toString(16)}-${Math.random().toString(16).slice(2)}`;
}

function isNetwork(e: unknown): boolean {
  return e instanceof ApiError && e.code === "network";
}

/** Thrown by a write that was queued instead of sent. */
export class QueuedOffline extends Error {
  constructor(public readonly entry: OutboxEntry) {
    super("Saved on this device; it will be sent when you are back online.");
    this.name = "QueuedOffline";
  }
}

export function isQueued(e: unknown): e is QueuedOffline {
  return e instanceof QueuedOffline;
}

type CacheRecord = { at: string; data: unknown };

export class OfflineEngine {
  private listeners = new Set<() => void>();
  private lastSeq = 0;
  private flushing: Promise<SyncResult> | null = null;

  constructor(
    private readonly kv: KV,
    readonly user: string,
    private readonly storage: Pick<Storage, "getItem" | "setItem" | "removeItem"> | null = typeof localStorage ===
    "undefined"
      ? null
      : localStorage,
  ) {}

  /* ---------- settings ---------- */

  get enabled(): boolean {
    return this.storage?.getItem(ENABLED_KEY(this.user)) === "1";
  }

  async setEnabled(on: boolean): Promise<void> {
    if (on) {
      this.storage?.setItem(ENABLED_KEY(this.user), "1");
      this.storage?.setItem(LAST_USER_KEY, this.user);
    } else {
      this.storage?.removeItem(ENABLED_KEY(this.user));
      if (this.storage?.getItem(LAST_USER_KEY) === this.user) this.storage?.removeItem(LAST_USER_KEY);
      await this.kv.clear("cache", `${this.user}|`);
      await this.kv.delete("meta", `${this.user}|me`);
    }
    this.emit();
  }

  /** Remove everything this person left on the device (sign-out). */
  async wipe(): Promise<void> {
    this.storage?.removeItem(ENABLED_KEY(this.user));
    if (this.storage?.getItem(LAST_USER_KEY) === this.user) this.storage?.removeItem(LAST_USER_KEY);
    await Promise.all([
      this.kv.clear("cache", `${this.user}|`),
      this.kv.clear("outbox", `${this.user}|`),
      this.kv.clear("meta", `${this.user}|`),
    ]);
    this.emit();
  }

  /* ---------- who is signed in, for starting up without a network ---------- */

  async saveProfile<T>(profile: T): Promise<void> {
    if (!this.enabled) return;
    await this.kv.put("meta", `${this.user}|me`, profile);
    this.storage?.setItem(LAST_USER_KEY, this.user);
  }

  async loadProfile<T>(): Promise<T | undefined> {
    return this.enabled ? this.kv.get<T>("meta", `${this.user}|me`) : undefined;
  }

  async setMeta(key: string, value: unknown): Promise<void> {
    await this.kv.put("meta", `${this.user}|${key}`, value);
    this.emit();
  }

  async getMeta<T>(key: string): Promise<T | undefined> {
    return this.kv.get<T>("meta", `${this.user}|${key}`);
  }

  /* ---------- reads ---------- */

  private cacheKey(company: string | undefined, path: string): string {
    return `${this.user}|${company ?? "-"}|${path}`;
  }

  async cached<T>(company: string | undefined, path: string): Promise<{ data: T; at: string } | undefined> {
    if (!this.enabled) return undefined;
    const r = await this.kv.get<CacheRecord>("cache", this.cacheKey(company, path));
    return r ? { data: r.data as T, at: r.at } : undefined;
  }

  async remember(company: string | undefined, path: string, data: unknown): Promise<void> {
    if (!this.enabled || data === undefined) return;
    await this.kv.put<CacheRecord>("cache", this.cacheKey(company, path), { at: new Date().toISOString(), data });
    if (Math.random() < 0.02) await this.trim();
  }

  /** Keep the newest CACHE_LIMIT reads. */
  async trim(): Promise<void> {
    const all = await this.kv.entries<CacheRecord>("cache", `${this.user}|`);
    if (all.length <= CACHE_LIMIT) return;
    all.sort(([, a], [, b]) => (a.at < b.at ? -1 : 1));
    for (const [k] of all.slice(0, all.length - CACHE_LIMIT)) await this.kv.delete("cache", k);
  }

  /** Show a queued edit in the cached copy of the record, so it survives a reload offline. */
  private async applyToCache(entry: OutboxEntry): Promise<void> {
    if (entry.method !== "PATCH" || !entry.body) return;
    const key = this.cacheKey(entry.company, entry.path);
    const r = await this.kv.get<CacheRecord>("cache", key);
    if (!r || typeof r.data !== "object" || r.data === null) return;
    await this.kv.put<CacheRecord>("cache", key, { at: r.at, data: applyPatch(r.data as Record<string, unknown>, entry.body) });
  }

  /* ---------- writes ---------- */

  async enqueue(input: {
    company: string;
    method: WriteMethod;
    path: string;
    body?: Record<string, unknown>;
    label: string;
    base?: Record<string, unknown>;
  }): Promise<OutboxEntry> {
    const now = new Date();
    this.lastSeq = Math.max(now.getTime(), this.lastSeq + 1, ...(await this.outbox()).map((e) => e.seq + 1));
    const entry: OutboxEntry = {
      ...input,
      base: input.base ? structuredClone(input.base) : undefined,
      id: uuid(),
      idempotencyKey: uuid(),
      createdAt: now.toISOString(),
      seq: this.lastSeq,
      status: "pending",
      attempts: 0,
    };
    await this.kv.put("outbox", this.outboxKey(entry), entry);
    await this.applyToCache(entry);
    this.emit();
    return entry;
  }

  private outboxKey(e: OutboxEntry): string {
    return `${this.user}|${String(e.seq).padStart(16, "0")}`;
  }

  async outbox(): Promise<OutboxEntry[]> {
    return (await this.kv.entries<OutboxEntry>("outbox", `${this.user}|`)).map(([, e]) => e);
  }

  private async save(e: OutboxEntry): Promise<void> {
    await this.kv.put("outbox", this.outboxKey(e), e);
  }

  async discard(id: string): Promise<void> {
    const e = (await this.outbox()).find((x) => x.id === id);
    if (e) await this.kv.delete("outbox", this.outboxKey(e));
    this.emit();
  }

  /** Send a failed change again as it is. */
  async retry(id: string): Promise<void> {
    const e = (await this.outbox()).find((x) => x.id === id);
    if (!e) return;
    e.status = "pending";
    e.error = undefined;
    await this.save(e);
    this.emit();
  }

  /** Settle a conflict with the person's choice per field, then queue it again. */
  async resolveConflict(id: string, choices: Record<string, "mine" | "theirs">): Promise<void> {
    const e = (await this.outbox()).find((x) => x.id === id);
    if (!e?.conflict) return;
    const patch = resolve(e.conflict.merge, e.conflict.theirs, choices);
    this.rebase(e, patch, e.conflict.theirs);
    await this.save(e);
    this.emit();
  }

  /** Point an edit at the server's current version. The body changes, so it needs a fresh key. */
  private rebase(e: OutboxEntry, patch: Record<string, Json>, theirs: Record<string, unknown>): void {
    e.body = { ...patch, version: theirs.version };
    e.base = theirs;
    e.idempotencyKey = uuid();
    e.status = "pending";
    e.conflict = undefined;
    e.error = undefined;
  }

  /**
   * Send queued writes in order. A change that fails or conflicts holds back
   * later changes to the same record; the rest go on. Stops at the first
   * network failure.
   */
  flush(send: Sender, current: Fetcher): Promise<SyncResult> {
    this.flushing ??= this.doFlush(send, current).finally(() => {
      this.flushing = null;
      this.emit();
    });
    return this.flushing;
  }

  get syncing(): boolean {
    return this.flushing !== null;
  }

  private async doFlush(send: Sender, current: Fetcher): Promise<SyncResult> {
    const result: SyncResult = { sent: 0, conflicts: 0, failed: 0, offline: false };
    const held = new Set<string>();
    for (const entry of await this.outbox()) {
      const record = recordKey(entry);
      if (entry.status !== "pending" || held.has(record)) {
        if (entry.status !== "pending") held.add(record);
        continue;
      }
      const outcome = await this.sendOne(entry, send, current);
      if (outcome === "offline") {
        result.offline = true;
        break;
      }
      if (outcome === "sent") result.sent++;
      else {
        held.add(record);
        if (outcome === "conflict") result.conflicts++;
        else if (outcome === "failed") result.failed++;
      }
      this.emit();
    }
    if (result.sent) await this.setMeta("lastSync", new Date().toISOString());
    return result;
  }

  private async sendOne(
    entry: OutboxEntry,
    send: Sender,
    current: Fetcher,
  ): Promise<"sent" | "conflict" | "failed" | "later" | "offline"> {
    for (let round = 0; round < 3; round++) {
      try {
        entry.attempts++;
        await send(entry);
        await this.kv.delete("outbox", this.outboxKey(entry));
        return "sent";
      } catch (e) {
        if (isNetwork(e)) {
          await this.save(entry);
          return "offline";
        }
        if (!(e instanceof ApiError)) throw e;
        if (e.status === 401 || e.status === 429 || e.status >= 500) {
          entry.error = e.message;
          await this.save(entry);
          return e.status === 401 ? "offline" : "later";
        }
        const versioned = entry.method === "PATCH" && typeof entry.body?.version === "number";
        if (e.status === 409 && versioned) {
          let theirs: Record<string, unknown>;
          try {
            theirs = await current(entry);
          } catch (inner) {
            if (isNetwork(inner)) return "offline";
            entry.status = "failed";
            entry.error = inner instanceof Error ? inner.message : String(inner);
            await this.save(entry);
            return "failed";
          }
          if (theirs.version === entry.body!.version) {
            // Not a newer version: the server refused this edit for another reason.
            entry.status = "failed";
            entry.error = e.message;
            await this.save(entry);
            return "failed";
          }
          const m = merge(entry.base ?? {}, entry.body!, theirs);
          if (m.conflicts.length === 0) {
            if (Object.keys(m.patch).length === 0) {
              // The record already says what this edit wanted.
              await this.kv.delete("outbox", this.outboxKey(entry));
              return "sent";
            }
            this.rebase(entry, m.patch, theirs);
            await this.save(entry);
            continue; // try again against the new version
          }
          entry.status = "conflict";
          entry.conflict = { theirs, merge: m };
          entry.error = undefined;
          await this.save(entry);
          return "conflict";
        }
        entry.status = "failed";
        entry.error = e.message;
        await this.save(entry);
        return "failed";
      }
    }
    entry.status = "failed";
    entry.error = "The record kept changing while this edit was being sent.";
    await this.save(entry);
    return "failed";
  }

  /* ---------- change notifications for the UI ---------- */

  subscribe(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private emit(): void {
    for (const fn of this.listeners) fn();
  }
}

/** A record with an edit applied (objects such as custom fields are merged, not replaced). */
export function applyPatch<T extends object>(record: T, patch: Record<string, unknown>): T {
  const rec: Record<string, unknown> = { ...(record as Record<string, unknown>) };
  for (const [k, v] of Object.entries(patch)) {
    if (k === "version") continue;
    const cur = rec[k];
    rec[k] =
      v && typeof v === "object" && !Array.isArray(v) && cur && typeof cur === "object" && !Array.isArray(cur)
        ? { ...(cur as object), ...(v as object) }
        : v;
  }
  return rec as T;
}

/** Changes to the same record must be sent in order. */
function recordKey(e: OutboxEntry): string {
  return `${e.company}|${e.method === "POST" ? `${e.path}#${e.id}` : e.path}`;
}
