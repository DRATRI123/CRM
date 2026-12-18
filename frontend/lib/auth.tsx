"use client";

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { ApiError, apiRequest, type LoginResponse, type Me, type RequestOptions, type AccessToken } from "./api";
import { LAST_USER_KEY, OfflineEngine, QueuedOffline, type OutboxEntry, type SyncResult } from "./offline/engine";
import { defaultStore, type KV } from "./offline/store";

type Status = "loading" | "authenticated" | "unauthenticated";

/** The refresh call could not reach the server (as opposed to "no session"). */
const OFFLINE = Symbol("offline");
type Refreshed = string | null | typeof OFFLINE;

const isNetwork = (e: unknown) => e instanceof ApiError && e.code === "network";

type AuthValue = {
  status: Status;
  me: Me | null;
  /** Authenticated request; refreshes the access token once on 401. */
  request: <T>(path: string, opts?: Omit<RequestOptions, "accessToken">) => Promise<T>;
  login: (email: string, password: string) => Promise<LoginResponse>;
  completeMfa: (mfaToken: string, code: string) => Promise<void>;
  register: (input: { email: string; full_name: string; password: string; locale: string }) => Promise<void>;
  logout: () => Promise<void>;
  reloadMe: () => Promise<Me | null>;
  /** Offline support for the signed-in person (null before sign-in). */
  offline: OfflineEngine | null;
  /** False after a request could not reach the server, until one succeeds. */
  reachable: boolean;
  /** Send changes made offline now. */
  syncNow: () => Promise<SyncResult | null>;
};

const AuthContext = createContext<AuthValue | null>(null);

/**
 * The access token lives only in memory (never localStorage) so XSS cannot
 * exfiltrate a long-lived credential; the refresh token is an HttpOnly cookie.
 * Refreshes are serialised across tabs with the Web Locks API so two tabs never
 * present the same rotating refresh token (which the server treats as theft).
 */
export function AuthProvider({ children, store }: { children: ReactNode; store?: KV }) {
  const [status, setStatus] = useState<Status>("loading");
  const [me, setMe] = useState<Me | null>(null);
  const [offline, setOffline] = useState<OfflineEngine | null>(null);
  const [reachable, setReachable] = useState(true);
  const token = useRef<string | null>(null);
  const inflight = useRef<Promise<Refreshed> | null>(null);
  const kv = useMemo(() => store ?? defaultStore(), [store]);
  const engineRef = useRef<OfflineEngine | null>(null);

  const engineFor = useCallback(
    (userId: string) => {
      if (engineRef.current?.user !== userId) {
        engineRef.current = new OfflineEngine(kv, userId);
        setOffline(engineRef.current);
      }
      return engineRef.current;
    },
    [kv],
  );

  const refresh = useCallback((): Promise<Refreshed> => {
    if (inflight.current) return inflight.current;
    const run = async (): Promise<Refreshed> => {
      try {
        const res = await apiRequest<AccessToken>("/api/v1/auth/refresh", { method: "POST", csrf: true });
        token.current = res.access_token;
        return res.access_token;
      } catch (e) {
        if (isNetwork(e)) return OFFLINE;
        token.current = null;
        return null;
      }
    };
    const locks = typeof navigator !== "undefined" ? navigator.locks : undefined;
    const locked: Promise<Refreshed> = locks
      ? (locks.request("crm-auth-refresh", run) as unknown as Promise<Refreshed>) // the lock resolves with the callback's awaited value
      : run();
    const p = locked.finally(() => {
      inflight.current = null;
    });
    inflight.current = p;
    return p;
  }, []);

  /** A request with the access token, refreshed once on 401. Never uses the offline cache. */
  const authed = useCallback(
    async <T,>(path: string, opts: Omit<RequestOptions, "accessToken"> = {}): Promise<T> => {
      const attempt = (t: string | null) => apiRequest<T>(path, { ...opts, accessToken: t ?? undefined });
      try {
        return await attempt(token.current);
      } catch (e) {
        if (!(e instanceof ApiError) || e.status !== 401) throw e;
        const t = await refresh();
        if (t === OFFLINE) throw new ApiError(0, "network", "Cannot reach the server");
        if (!t) {
          setMe(null);
          setStatus("unauthenticated");
          throw e;
        }
        return attempt(t);
      }
    },
    [refresh],
  );

  const request = useCallback(
    async <T,>(path: string, opts: Omit<RequestOptions, "accessToken"> = {}): Promise<T> => {
      const engine = engineRef.current?.enabled ? engineRef.current : null;
      const method = opts.method ?? "GET";
      const read = method === "GET" && opts.responseType !== "blob";
      const queue = async (): Promise<never> => {
        const entry = await engine!.enqueue({
          company: opts.companyId!,
          method: method as OutboxEntry["method"],
          path,
          body: opts.body as Record<string, unknown> | undefined,
          label: opts.offline!.label,
          base: opts.offline!.base as Record<string, unknown> | undefined,
        });
        throw new QueuedOffline(entry);
      };
      const canQueue = !!engine && !read && !!opts.offline && !!opts.companyId && !opts.file;
      if (canQueue && typeof navigator !== "undefined" && navigator.onLine === false) return queue();
      try {
        const res = await authed<T>(path, opts);
        setReachable(true);
        if (read && engine) void engine.remember(opts.companyId, path, res);
        return res;
      } catch (e) {
        if (!isNetwork(e)) throw e;
        setReachable(false);
        if (engine && read) {
          const hit = await engine.cached<T>(opts.companyId, path);
          if (hit) return hit.data;
        }
        if (canQueue) return queue();
        throw e;
      }
    },
    [authed],
  );

  const reloadMe = useCallback(async () => {
    try {
      const m = await request<Me>("/api/v1/me");
      setMe(m);
      setStatus("authenticated");
      void engineFor(m.user.id).saveProfile(m);
      return m;
    } catch (e) {
      // Offline with a profile already shown: stay signed in.
      if (isNetwork(e) && engineRef.current) return null;
      setMe(null);
      setStatus("unauthenticated");
      return null;
    }
  }, [request, engineFor]);

  const syncNow = useCallback(async () => {
    const engine = engineRef.current;
    if (!engine || !token.current) return null;
    const res = await engine.flush(
      (e) =>
        authed(e.path, { method: e.method, body: e.body, companyId: e.company, headers: { "Idempotency-Key": e.idempotencyKey } }),
      (e) => authed<Record<string, unknown>>(e.path, { companyId: e.company }),
    );
    setReachable(!res.offline);
    return res;
  }, [authed]);

  /** Start up: with a session, load the profile; without a network, use the one saved on this device. */
  useEffect(() => {
    void (async () => {
      const t = await refresh();
      if (typeof t === "string") {
        await reloadMe();
        return;
      }
      if (t === OFFLINE) {
        const last = typeof localStorage === "undefined" ? null : localStorage.getItem(LAST_USER_KEY);
        if (last) {
          const engine = engineFor(last);
          const saved = await engine.loadProfile<Me>();
          if (saved) {
            setMe(saved);
            setReachable(false);
            setStatus("authenticated");
            return;
          }
        }
      }
      setStatus("unauthenticated");
    })();
  }, [refresh, reloadMe, engineFor]);

  /** Back online: get a token if starting offline left us without one, then send queued changes. */
  useEffect(() => {
    if (status !== "authenticated") return;
    let stopped = false;
    const reconnect = async () => {
      if (stopped) return;
      if (!token.current) {
        const t = await refresh();
        if (t === OFFLINE) return;
        if (!t) {
          setMe(null);
          setStatus("unauthenticated");
          return;
        }
        await reloadMe();
      }
      const engine = engineRef.current;
      if (engine && (await engine.outbox()).some((e) => e.status === "pending")) await syncNow();
    };
    void reconnect();
    window.addEventListener("online", reconnect);
    const timer = window.setInterval(reconnect, 60_000);
    return () => {
      stopped = true;
      window.removeEventListener("online", reconnect);
      window.clearInterval(timer);
    };
  }, [status, refresh, reloadMe, syncNow]);

  const login = useCallback(
    async (email: string, password: string) => {
      const res = await apiRequest<LoginResponse>("/api/v1/auth/login", { method: "POST", body: { email, password } });
      if (res.status === "authenticated") {
        token.current = res.access_token;
        await reloadMe();
      }
      return res;
    },
    [reloadMe],
  );

  const completeMfa = useCallback(
    async (mfaToken: string, code: string) => {
      const res = await apiRequest<LoginResponse>("/api/v1/auth/login/mfa", {
        method: "POST",
        body: { mfa_token: mfaToken, code },
      });
      if (res.status === "authenticated") {
        token.current = res.access_token;
        await reloadMe();
      }
    },
    [reloadMe],
  );

  const register = useCallback(
    async (input: { email: string; full_name: string; password: string; locale: string }) => {
      const res = await apiRequest<LoginResponse>("/api/v1/auth/register", { method: "POST", body: input });
      if (res.status === "authenticated") {
        token.current = res.access_token;
        await reloadMe();
      }
    },
    [reloadMe],
  );

  const logout = useCallback(async () => {
    try {
      await engineRef.current?.wipe();
      await apiRequest("/api/v1/auth/logout", { method: "POST", csrf: true });
    } finally {
      token.current = null;
      engineRef.current = null;
      setOffline(null);
      setMe(null);
      setStatus("unauthenticated");
    }
  }, []);

  const value = useMemo(
    () => ({ status, me, request, login, completeMfa, register, logout, reloadMe, offline, reachable, syncNow }),
    [status, me, request, login, completeMfa, register, logout, reloadMe, offline, reachable, syncNow],
  );
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth must be used inside <AuthProvider>");
  return ctx;
}

/** Only allow same-origin relative redirects after sign-in. */
export function safeNext(next: string | null | undefined): string {
  if (!next || !next.startsWith("/") || next.startsWith("//") || next.startsWith("/\\")) return "/";
  return next;
}
