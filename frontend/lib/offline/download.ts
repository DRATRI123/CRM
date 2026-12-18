/**
 * "Download for offline": read the person's own work through the normal API
 * client, which keeps each answer on the device. Lists use the pages' default
 * filters, so opening a page offline finds the same request already answered.
 */
import type { Paged } from "../api";
import { customerListPath, leadListPath, recordDocumentsPath, taskListPath, timelinePath } from "./paths";

type Api = <T>(path: string) => Promise<T>;
type Row = { id: string };

export type DownloadSummary = { at: string; leads: number; customers: number; tasks: number; failed: number };

/** At most this many records of each kind get their detail pages saved. */
export const DETAIL_LIMIT = 100;

export async function downloadForOffline(
  api: Api,
  can: (permission: string) => boolean,
  onProgress?: (done: number, total: number) => void,
): Promise<DownloadSummary> {
  let failed = 0;
  const get = async <T,>(path: string): Promise<T | undefined> => {
    try {
      return await api<T>(path);
    } catch {
      failed++;
      return undefined;
    }
  };

  // Shared lists the record pages and forms use.
  const shared = ["/api/v1/company/access", "/api/v1/members?status=active"];
  const leads = can("crm.leads.view");
  const customers = can("crm.customers.view");
  const tasks = can("work.tasks.view");
  if (leads) shared.push("/api/v1/lead-sources", "/api/v1/crm/tags", "/api/v1/custom/entities/lead");
  if (customers) shared.push("/api/v1/segments", "/api/v1/custom/entities/customer");
  if (tasks) shared.push("/api/v1/projects?per_page=100", "/api/v1/timer", "/api/v1/custom/entities/task");
  await Promise.all(shared.map((p) => get(p)));

  const myLeads = leads ? await get<Paged<Row>>(leadListPath({ view: "mine" })) : undefined;
  if (leads) await get(leadListPath({ view: "open" }));
  const myCustomers = customers ? await get<Paged<Row>>(customerListPath({ mine: true })) : undefined;
  if (customers) await get(customerListPath({}));
  const myTasks = tasks ? await get<{ data: Row[] }>(taskListPath({ assignee: "me" })) : undefined;

  const details: string[][] = [
    ...(myLeads?.data ?? [])
      .slice(0, DETAIL_LIMIT)
      .map((l) => [`/api/v1/leads/${l.id}`, timelinePath({ leadId: l.id }), recordDocumentsPath("lead", l.id)]),
    ...(myCustomers?.data ?? [])
      .slice(0, DETAIL_LIMIT)
      .map((c) => [`/api/v1/customers/${c.id}`, timelinePath({ customerId: c.id }), recordDocumentsPath("customer", c.id)]),
    ...(myTasks?.data ?? []).slice(0, DETAIL_LIMIT).map((t) => [`/api/v1/tasks/${t.id}`]),
  ];
  let done = 0;
  onProgress?.(0, details.length);
  // A few at a time: fast enough, gentle on the server.
  for (let i = 0; i < details.length; i += 4) {
    await Promise.all(details.slice(i, i + 4).map((paths) => Promise.all(paths.map((p) => get(p)))));
    done = Math.min(details.length, i + 4);
    onProgress?.(done, details.length);
  }
  return {
    at: new Date().toISOString(),
    leads: Math.min(myLeads?.data.length ?? 0, DETAIL_LIMIT),
    customers: Math.min(myCustomers?.data.length ?? 0, DETAIL_LIMIT),
    tasks: Math.min(myTasks?.data.length ?? 0, DETAIL_LIMIT),
    failed,
  };
}
