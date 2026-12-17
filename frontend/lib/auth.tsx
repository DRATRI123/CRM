"use client";

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { ApiError, apiRequest, type LoginResponse, type Me, type RequestOptions, type AccessToken } from "./api";

type Status = "loading" | "authenticated" | "unauthenticated";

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
};

const AuthContext = createContext<AuthValue | null>(null);

/**
 * The access token lives only in memory (never localStorage) so XSS cannot
 * exfiltrate a long-lived credential; the refresh token is an HttpOnly cookie.
 * Refreshes are serialised across tabs with the Web Locks API so two tabs never
 * present the same rotating refresh token (which the server treats as theft).
 */
export function AuthProvider({ children }: { children: ReactNode }) {
  const [status, setStatus] = useState<Status>("loading");
  const [me, setMe] = useState<Me | null>(null);
  const token = useRef<string | null>(null);
  const inflight = useRef<Promise<string | null> | null>(null);

  const refresh = useCallback((): Promise<string | null> => {
    if (inflight.current) return inflight.current;
    const run = async () => {
      try {
        const res = await apiRequest<AccessToken>("/api/v1/auth/refresh", { method: "POST", csrf: true });
        token.current = res.access_token;
        return res.access_token;
      } catch {
        token.current = null;
        return null;
      }
    };
    const locks = typeof navigator !== "undefined" ? navigator.locks : undefined;
    const locked: Promise<string | null> = locks
      ? (locks.request("crm-auth-refresh", run) as unknown as Promise<string | null>) // the lock resolves with the callback's awaited value
      : run();
    const p = locked.finally(() => {
      inflight.current = null;
    });
    inflight.current = p;
    return p;
  }, []);

  const request = useCallback(
    async <T,>(path: string, opts: Omit<RequestOptions, "accessToken"> = {}): Promise<T> => {
      const attempt = (t: string | null) => apiRequest<T>(path, { ...opts, accessToken: t ?? undefined });
      try {
        return await attempt(token.current);
      } catch (e) {
        if (!(e instanceof ApiError) || e.status !== 401) throw e;
        const t = await refresh();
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

  const reloadMe = useCallback(async () => {
    try {
      const m = await request<Me>("/api/v1/me");
      setMe(m);
      setStatus("authenticated");
      return m;
    } catch {
      setMe(null);
      setStatus("unauthenticated");
      return null;
    }
  }, [request]);

  useEffect(() => {
    void (async () => {
      const t = await refresh();
      if (t) await reloadMe();
      else setStatus("unauthenticated");
    })();
  }, [refresh, reloadMe]);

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
      await apiRequest("/api/v1/auth/logout", { method: "POST", csrf: true });
    } finally {
      token.current = null;
      setMe(null);
      setStatus("unauthenticated");
    }
  }, []);

  const value = useMemo(
    () => ({ status, me, request, login, completeMfa, register, logout, reloadMe }),
    [status, me, request, login, completeMfa, register, logout, reloadMe],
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
