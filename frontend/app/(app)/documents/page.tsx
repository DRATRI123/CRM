"use client";

import { Suspense, useCallback, useEffect, useState } from "react";
import { useRouter, useSearchParams } from "next/navigation";
import { FolderOpen, Search, Upload } from "lucide-react";

import { DocumentRow } from "@/components/documents/document-row";
import { UploadDialog } from "@/components/documents/upload-dialog";
import { Pager } from "@/components/crm/pager";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { DocumentPage } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

const PER_PAGE = 25;

export default function DocumentsPage() {
  return (
    <Suspense fallback={null}>
      <Library />
    </Suspense>
  );
}

function Library() {
  const { t } = useI18n();
  const { api } = useCompany();
  const router = useRouter();
  const params = useSearchParams();
  const view = params.get("view") === "expiring" ? "expiring" : "all";
  const category = params.get("category") ?? "";
  const page = Math.max(1, Number(params.get("page") ?? 1) || 1);
  const [q, setQ] = useState(params.get("q") ?? "");
  const [debounced, setDebounced] = useState(q);
  const [uploading, setUploading] = useState(false);
  const [categories, setCategories] = useState<string[]>([]);

  useEffect(() => {
    const id = window.setTimeout(() => setDebounced(q.trim()), 250);
    return () => window.clearTimeout(id);
  }, [q]);

  const set = useCallback(
    (patch: Record<string, string | null>) => {
      const next = new URLSearchParams(params.toString());
      for (const [k, v] of Object.entries(patch)) {
        if (v) next.set(k, v);
        else next.delete(k);
      }
      if (!("page" in patch)) next.delete("page");
      router.replace(`/documents${next.size ? `?${next}` : ""}`);
    },
    [params, router],
  );

  useEffect(() => {
    if ((params.get("q") ?? "") !== debounced) set({ q: debounced || null });
  }, [debounced, params, set]);

  const fetcher = useCallback(() => {
    const s = new URLSearchParams({ page: String(page), per_page: String(PER_PAGE) });
    if (debounced) s.set("q", debounced);
    if (category) s.set("category", category);
    if (view === "expiring") s.set("expiring", "true");
    return api<DocumentPage>(`/api/v1/documents?${s}`);
  }, [api, page, debounced, category, view]);
  const { data, error, reload } = useResource(fetcher);

  const loadCategories = useCallback(() => {
    api<string[]>("/api/v1/documents/categories").then(setCategories, () => setCategories([]));
  }, [api]);
  useEffect(loadCategories, [loadCategories]);

  const filtered = !!(debounced || category);

  return (
    <>
      <PageHeader
        title={t("doc.libraryTitle")}
        description={t("doc.librarySubtitle")}
        actions={
          data?.can_upload && (
            <Button variant="primary" onClick={() => setUploading(true)}>
              <Upload className="size-4" />
              {t("doc.upload")}
            </Button>
          )
        }
      />
      <div className="mb-4 flex flex-col gap-3 sm:flex-row sm:items-center">
        <Tabs
          value={view}
          onChange={(v) => set({ view: v === "all" ? null : v })}
          label={t("doc.libraryTitle")}
          items={[
            { key: "all", label: t("doc.all") },
            { key: "expiring", label: t("doc.expiringTab") },
          ]}
        />
        <div className="relative flex-1">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
          <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("doc.search")} aria-label={t("doc.search")} className="pl-9" />
        </div>
        <Select value={category} onChange={(e) => set({ category: e.target.value || null })} aria-label={t("doc.category")} className="sm:w-48">
          <option value="">{t("doc.allCategories")}</option>
          {categories.map((c) => (
            <option key={c} value={c}>
              {c}
            </option>
          ))}
        </Select>
      </div>
      {error ? (
        <Alert tone="danger">{t("doc.loadFailed")}</Alert>
      ) : (
        <Card className="overflow-hidden">
          {!data ? (
            <SkeletonRows rows={5} />
          ) : data.items.length === 0 ? (
            <EmptyState
              icon={FolderOpen}
              title={filtered ? t("doc.noMatches") : view === "expiring" ? t("doc.noneExpiring") : t("doc.emptyTitle")}
              description={filtered || view === "expiring" ? undefined : t("doc.emptyHint")}
              action={
                !filtered && view === "all" && data.can_upload ? (
                  <Button variant="primary" onClick={() => setUploading(true)}>
                    <Upload className="size-4" />
                    {t("doc.upload")}
                  </Button>
                ) : undefined
              }
            />
          ) : (
            <ul className="divide-y divide-border">
              {data.items.map((d) => (
                <DocumentRow key={d.id} d={d} />
              ))}
            </ul>
          )}
        </Card>
      )}
      {data && data.total > PER_PAGE && (
        <Pager page={page} perPage={PER_PAGE} total={data.total} onPage={(p) => set({ page: p > 1 ? String(p) : null })} />
      )}
      <UploadDialog
        open={uploading}
        onClose={() => setUploading(false)}
        onUploaded={() => {
          void reload();
          loadCategories();
        }}
      />
    </>
  );
}
