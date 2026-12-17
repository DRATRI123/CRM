"use client";

import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

import { ApiError, type MembershipSummary, type MyAccess, type RequestOptions } from "./api";
import { useAuth } from "./auth";

export const COMPANY_STORAGE_KEY = "crm.company";

type CompanyValue = {
  companies: MembershipSummary[];
  active: MembershipSummary | null;
  access: MyAccess | null;
  /** Cosmetic permission check for the UI; the API enforces the real one. */
  can: (permission: string) => boolean;
  switchTo: (companyId: string) => void;
  /** Request scoped to the active company (adds X-Company-Id). */
  api: <T>(path: string, opts?: Omit<RequestOptions, "accessToken" | "companyId">) => Promise<T>;
  reloadAccess: () => Promise<void>;
};

const CompanyContext = createContext<CompanyValue | null>(null);

/** Pick the remembered company if the user still belongs to it, else the first one. */
export function pickActive(companies: MembershipSummary[], remembered: string | null): MembershipSummary | null {
  return companies.find((c) => c.company_id === remembered) ?? companies[0] ?? null;
}

export function CompanyProvider({ children }: { children: ReactNode }) {
  const { me, request, reloadMe } = useAuth();
  const companies = useMemo(() => me?.companies ?? [], [me]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [access, setAccess] = useState<MyAccess | null>(null);

  useEffect(() => {
    setActiveId((cur) => pickActive(companies, cur ?? localStorage.getItem(COMPANY_STORAGE_KEY))?.company_id ?? null);
  }, [companies]);

  const active = useMemo(() => companies.find((c) => c.company_id === activeId) ?? null, [companies, activeId]);

  const switchTo = useCallback((id: string) => {
    localStorage.setItem(COMPANY_STORAGE_KEY, id);
    setAccess(null);
    setActiveId(id);
  }, []);

  const loadAccess = useCallback(
    async (companyId: string) => {
      try {
        const a = await request<MyAccess>("/api/v1/company/access", { companyId });
        setAccess(a);
      } catch (e) {
        // Removed or suspended since sign-in: refresh the company list.
        if (e instanceof ApiError && e.status === 403) await reloadMe();
      }
    },
    [request, reloadMe],
  );

  useEffect(() => {
    if (active) {
      localStorage.setItem(COMPANY_STORAGE_KEY, active.company_id);
      void loadAccess(active.company_id);
    } else {
      setAccess(null);
    }
  }, [active, loadAccess]);

  const permissionSet = useMemo(() => new Set(access?.permissions.map((p) => p.key) ?? []), [access]);
  const can = useCallback((p: string) => !!access && (access.is_owner || permissionSet.has(p)), [access, permissionSet]);

  const api = useCallback(
    <T,>(path: string, opts: Omit<RequestOptions, "accessToken" | "companyId"> = {}) => {
      if (!activeId) return Promise.reject(new ApiError(400, "bad_request", "No active company"));
      return request<T>(path, { ...opts, companyId: activeId });
    },
    [request, activeId],
  );

  const reloadAccess = useCallback(async () => {
    if (activeId) await loadAccess(activeId);
  }, [activeId, loadAccess]);

  const value = useMemo(
    () => ({ companies, active, access, can, switchTo, api, reloadAccess }),
    [companies, active, access, can, switchTo, api, reloadAccess],
  );
  return <CompanyContext.Provider value={value}>{children}</CompanyContext.Provider>;
}

export function useCompany(): CompanyValue {
  const ctx = useContext(CompanyContext);
  if (!ctx) throw new Error("useCompany must be used inside <CompanyProvider>");
  return ctx;
}

/** Two-letter monogram for a company or person name. */
export function monogram(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  const letters = parts.length > 1 ? [parts[0]![0], parts[1]![0]] : [...(parts[0] ?? "?")].slice(0, 2);
  return letters.join("").toUpperCase();
}
