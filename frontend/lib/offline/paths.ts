/**
 * API paths shared by the pages and the offline download, so what is saved
 * for offline use is exactly what the pages ask for.
 */
import { query } from "../crm";

export const LEADS_PER_PAGE = 25;
export const CUSTOMERS_PER_PAGE = 25;
export const TASKS_PER_PAGE = 50;

export type LeadListView = "open" | "mine" | "unassigned" | "all";

export function leadListPath(f: {
  q?: string;
  status?: string;
  view?: LeadListView;
  source?: string;
  tag?: string;
  sort?: string;
  custom?: string;
  page?: number;
}): string {
  const view = f.view ?? "open";
  return `/api/v1/leads${query({
    q: f.q,
    status: f.status || (view === "all" ? "all" : "open"),
    owner: view === "mine" ? "me" : view === "unassigned" ? "unassigned" : undefined,
    source_id: f.source,
    tag: f.tag,
    sort: f.sort ?? "recent",
    custom: f.custom,
    page: f.page ?? 1,
    per_page: LEADS_PER_PAGE,
  })}`;
}

export function customerListPath(f: {
  q?: string;
  kind?: string;
  status?: string;
  mine?: boolean;
  tag?: string;
  segment?: string;
  sort?: string;
  custom?: string;
  page?: number;
}): string {
  return `/api/v1/customers${query({
    q: f.q,
    kind: f.kind,
    status: f.status ?? "active",
    owner: f.mine ? "me" : undefined,
    tag: f.tag,
    segment_id: f.segment,
    sort: f.sort ?? "name",
    custom: f.custom,
    page: f.page ?? 1,
    per_page: CUSTOMERS_PER_PAGE,
  })}`;
}

export function taskListPath(f: {
  assignee?: string;
  status?: string;
  priority?: string;
  projectId?: string;
  due?: string;
  sort?: string;
  q?: string;
  custom?: string;
  page?: number;
}): string {
  return `/api/v1/tasks${query({
    assignee: f.assignee,
    status: f.status ?? "open",
    priority: f.priority,
    project_id: f.projectId,
    due: f.due,
    sort: f.sort ?? "due",
    q: f.q,
    custom: f.custom,
    page: f.page ?? 1,
    per_page: TASKS_PER_PAGE,
  })}`;
}

export function timelinePath(f: { leadId?: string; customerId?: string; opportunityId?: string; kind?: string; before?: string }): string {
  return `/api/v1/crm/timeline${query({
    lead_id: f.leadId,
    customer_id: f.customerId,
    opportunity_id: f.opportunityId,
    kind: f.kind,
    before: f.before,
  })}`;
}

export function recordDocumentsPath(recordType: string, recordId: string): string {
  return `/api/v1/documents?record_type=${recordType}&record_id=${recordId}&per_page=50`;
}
