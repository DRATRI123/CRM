"use client";

import { useCallback } from "react";

import type { Pipeline, SalesSummary } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { useResource } from "@/lib/use-resource";

/** Pipelines with stages (needs opportunity view or pipeline management). */
export function usePipelines() {
  const { api, active, can } = useCompany();
  const allowed = can("sales.opportunities.view") || can("sales.pipelines.manage");
  const fetcher = useCallback(() => api<Pipeline[]>("/api/v1/pipelines"), [api]);
  return useResource(active && allowed ? fetcher : null);
}

/** The company's currency, for documents that are not tied to an opportunity yet. */
export function useSalesCurrency(enabled: boolean): string | undefined {
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<SalesSummary>("/api/v1/sales/summary"), [api]);
  return useResource(active && enabled ? fetcher : null).data?.currency;
}
