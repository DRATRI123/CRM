"use client";

import { useCallback, useState } from "react";
import { History } from "lucide-react";

import { ActivityItem } from "@/components/org/activity-item";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { AuditEntry } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const PAGE = 50;
const FILTERS = ["", "company.member.", "company.invitation.", "company.branch.", "company.department.", "company.profile."] as const;

export default function ActivityPage() {
  const { t } = useI18n();
  const { api, active } = useCompany();
  const [filter, setFilter] = useState<string>("");
  const [older, setOlder] = useState<AuditEntry[]>([]);
  const [more, setMore] = useState({ busy: false, done: false });

  const fetcher = useCallback(() => {
    setOlder([]);
    setMore({ busy: false, done: false });
    const qs = new URLSearchParams({ limit: String(PAGE) });
    if (filter) qs.set("action", filter);
    return api<AuditEntry[]>(`/api/v1/audit-logs?${qs}`);
  }, [api, filter]);
  const { data, loading, error } = useResource(active ? fetcher : null);
  const entries = [...(data ?? []), ...older];

  const loadMore = async () => {
    const last = entries[entries.length - 1];
    if (!last) return;
    setMore({ busy: true, done: false });
    const qs = new URLSearchParams({ limit: String(PAGE), before: last.id });
    if (filter) qs.set("action", filter);
    try {
      const page = await api<AuditEntry[]>(`/api/v1/audit-logs?${qs}`);
      setOlder((o) => [...o, ...page]);
      setMore({ busy: false, done: page.length < PAGE });
    } catch {
      setMore({ busy: false, done: false });
    }
  };

  return (
    <>
      <PageHeader
        title={t("nav.activity")}
        description={t("activity.subtitle")}
        actions={
          <div className="w-56">
            <label htmlFor="activity-filter" className="sr-only">{t("activity.filter")}</label>
            <Select id="activity-filter" value={filter} onChange={(e) => setFilter(e.target.value)}>
              {FILTERS.map((f) => (
                <option key={f} value={f}>{t(`activity.filter.${f ? f.split(".")[1]! : "all"}` as "activity.filter.all")}</option>
              ))}
            </Select>
          </div>
        }
      />
      {error ? (
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      ) : (
        <Card className="overflow-hidden">
          {loading && !data ? (
            <SkeletonRows rows={6} />
          ) : entries.length === 0 ? (
            <EmptyState icon={History} title={t("activity.empty")} />
          ) : (
            <>
              <ul className="divide-y divide-border">
                {entries.map((e) => (
                  <ActivityItem key={e.id} e={e} />
                ))}
              </ul>
              {(data?.length ?? 0) >= PAGE && !more.done && (
                <div className="border-t border-border p-3 text-center">
                  <Button variant="ghost" size="sm" loading={more.busy} onClick={() => void loadMore()}>
                    {t("activity.loadMore")}
                  </Button>
                </div>
              )}
            </>
          )}
        </Card>
      )}
    </>
  );
}
