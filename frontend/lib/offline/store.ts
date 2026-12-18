/**
 * A tiny key-value store over IndexedDB (one database, a few object stores),
 * with an in-memory twin for tests and for browsers without IndexedDB.
 */

export type StoreName = "cache" | "outbox" | "meta";

export interface KV {
  get<T>(store: StoreName, key: string): Promise<T | undefined>;
  put<T>(store: StoreName, key: string, value: T): Promise<void>;
  delete(store: StoreName, key: string): Promise<void>;
  /** All entries whose key starts with `prefix`, in key order. */
  entries<T>(store: StoreName, prefix: string): Promise<[string, T][]>;
  /** Remove every entry whose key starts with `prefix`. */
  clear(store: StoreName, prefix: string): Promise<void>;
}

const DB_NAME = "crm-offline";
const DB_VERSION = 1;
const STORES: StoreName[] = ["cache", "outbox", "meta"];

function req<T>(r: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}

function range(prefix: string): IDBKeyRange | undefined {
  return prefix ? IDBKeyRange.bound(prefix, `${prefix}\uffff`) : undefined;
}

export function idbStore(): KV {
  let opened: Promise<IDBDatabase> | null = null;
  const db = () => {
    opened ??= new Promise((resolve, reject) => {
      const r = indexedDB.open(DB_NAME, DB_VERSION);
      r.onupgradeneeded = () => {
        for (const s of STORES) if (!r.result.objectStoreNames.contains(s)) r.result.createObjectStore(s);
      };
      r.onsuccess = () => resolve(r.result);
      r.onerror = () => reject(r.error);
    });
    return opened;
  };
  const tx = async (store: StoreName, mode: IDBTransactionMode) => (await db()).transaction(store, mode).objectStore(store);
  return {
    async get(store, key) {
      return req((await tx(store, "readonly")).get(key));
    },
    async put(store, key, value) {
      await req((await tx(store, "readwrite")).put(value, key));
    },
    async delete(store, key) {
      await req((await tx(store, "readwrite")).delete(key));
    },
    async entries<T>(store: StoreName, prefix: string) {
      const s = await tx(store, "readonly");
      const [keys, values] = await Promise.all([req(s.getAllKeys(range(prefix))), req(s.getAll(range(prefix)))]);
      return keys.map((k, i) => [String(k), values[i] as T] as [string, T]);
    },
    async clear(store, prefix) {
      const s = await tx(store, "readwrite");
      const r = range(prefix);
      await req(r ? s.delete(r) : s.clear());
    },
  };
}

export function memoryStore(): KV {
  const data: Record<StoreName, Map<string, unknown>> = { cache: new Map(), outbox: new Map(), meta: new Map() };
  const clone = <T,>(v: T): T => (v === undefined ? v : structuredClone(v));
  return {
    async get<T>(store: StoreName, key: string) {
      return clone(data[store].get(key) as T | undefined);
    },
    async put(store, key, value) {
      data[store].set(key, clone(value));
    },
    async delete(store, key) {
      data[store].delete(key);
    },
    async entries<T>(store: StoreName, prefix: string) {
      return [...data[store].entries()]
        .filter(([k]) => k.startsWith(prefix))
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([k, v]) => [k, clone(v as T)] as [string, T]);
    },
    async clear(store, prefix) {
      for (const k of [...data[store].keys()]) if (k.startsWith(prefix)) data[store].delete(k);
    },
  };
}

export function defaultStore(): KV {
  return typeof indexedDB === "undefined" ? memoryStore() : idbStore();
}
