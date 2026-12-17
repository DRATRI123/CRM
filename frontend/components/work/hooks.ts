"use client";

import { useCallback, useEffect, useState } from "react";

import type { ProjectDetail, ProjectPage, TimeEntry } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { useResource } from "@/lib/use-resource";

/** Projects the caller can see (for pickers); open ones first. */
export function useProjectOptions() {
  const { api, active, can } = useCompany();
  const allowed = can("work.projects.view");
  const fetcher = useCallback(() => api<ProjectPage>("/api/v1/projects?per_page=100"), [api]);
  const res = useResource(active && allowed ? fetcher : null);
  return res.data?.data ?? [];
}

/** One project's members and milestones, for the task sheet. */
export function useProjectDetail(id: string | null) {
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<ProjectDetail>(`/api/v1/projects/${id}`), [api, id]);
  return useResource(active && id ? fetcher : null);
}

/** The caller's running timer (refreshed on demand). */
export function useRunningTimer() {
  const { api, active, can } = useCompany();
  const allowed = can("work.tasks.view");
  const fetcher = useCallback(() => api<TimeEntry | null>("/api/v1/timer"), [api]);
  return useResource(active && allowed ? fetcher : null);
}

/** A clock that ticks every second while `on`. */
export function useNow(on: boolean): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    if (!on) return;
    const h = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(h);
  }, [on]);
  return now;
}
