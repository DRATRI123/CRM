"use client";

import { useCallback, useMemo } from "react";

import type { LeadSource, Member } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { useResource } from "@/lib/use-resource";

/** Active members (empty without `company.members.view`), for owner pickers and names. */
export function useMembers() {
  const { api, active, can } = useCompany();
  const allowed = can("company.members.view");
  const fetcher = useCallback(() => api<Member[]>("/api/v1/members?status=active"), [api]);
  const res = useResource(active && allowed ? fetcher : null);
  const list = useMemo(() => res.data ?? [], [res.data]);
  const byUser = useMemo(() => new Map(list.map((m) => [m.user_id, m.display_name || m.full_name])), [list]);
  return { members: list, nameOf: (id: unknown) => (typeof id === "string" ? (byUser.get(id) ?? "—") : "—") };
}

export function useSources() {
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<LeadSource[]>("/api/v1/lead-sources"), [api]);
  return useResource(active ? fetcher : null);
}

export function useTagSuggestions() {
  const { api, active, can } = useCompany();
  const allowed = can("crm.leads.view") || can("crm.customers.view");
  const fetcher = useCallback(() => api<string[]>("/api/v1/crm/tags"), [api]);
  return useResource(active && allowed ? fetcher : null).data ?? [];
}
