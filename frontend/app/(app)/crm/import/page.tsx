"use client";

import Link from "next/link";
import { Suspense, useCallback, useEffect, useMemo, useState } from "react";
import { useSearchParams } from "next/navigation";
import { ArrowLeft, CheckCircle2, FileSpreadsheet, History } from "lucide-react";

import { DropZone, uploadError } from "@/components/documents/upload-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert, Field } from "@/components/ui/field";
import { EmptyState, PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { ImportEntity, ImportField, ImportProblem, ImportRecord, ImportResult, ParsedImportFile } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { actionError } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { autoMap, missingRequired } from "@/lib/integrations";
import { useResource } from "@/lib/use-resource";

const ACCEPT = ".csv,.tsv,.txt,.xlsx,.xls,.ods,text/csv";
const SHOWN_PROBLEMS = 100;

export default function ImportPage() {
  return (
    <Suspense fallback={null}>
      <Importer />
    </Suspense>
  );
}

function Importer() {
  const { t, formatRelative, formatDateTime } = useI18n();
  const { api, can, access } = useCompany();
  const entity: ImportEntity = useSearchParams().get("entity") === "customer" ? "customer" : "lead";
  const plural = entity === "lead" ? "leads" : "customers";
  const allowed = can("crm.imports.create") && can(`crm.${plural}.create`);

  const [file, setFile] = useState<File | null>(null);
  const [parsed, setParsed] = useState<ParsedImportFile | null>(null);
  const [mapping, setMapping] = useState<Record<number, string>>({});
  const [duplicates, setDuplicates] = useState<"skip" | "create">("skip");
  const [kind, setKind] = useState<"individual" | "business">("individual");
  const [busy, setBusy] = useState<"parse" | "check" | "import" | null>(null);
  const [error, setError] = useState<string>();
  const [result, setResult] = useState<ImportResult | null>(null);

  const fieldsFetcher = useCallback(() => api<ImportField[]>(`/api/v1/imports/fields?entity=${entity}`), [api, entity]);
  const fields = useResource(allowed ? fieldsFetcher : null);
  const historyFetcher = useCallback(() => api<ImportRecord[]>("/api/v1/imports"), [api]);
  const history = useResource(allowed ? historyFetcher : null);

  // A different record type starts over.
  useEffect(() => {
    setFile(null);
    setParsed(null);
    setResult(null);
    setError(undefined);
  }, [entity]);

  useEffect(() => {
    if (parsed && fields.data) setMapping(autoMap(parsed.headers, fields.data));
  }, [parsed, fields.data]);

  const missing = useMemo(() => (fields.data ? missingRequired(mapping, fields.data) : []), [mapping, fields.data]);
  const used = new Set(Object.values(mapping));

  const choose = async (f: File) => {
    setFile(f);
    setParsed(null);
    setResult(null);
    setError(undefined);
    setBusy("parse");
    try {
      setParsed(await api<ParsedImportFile>("/api/v1/imports/parse", { method: "POST", file: f }));
    } catch (e) {
      setError(uploadError(e, t));
    } finally {
      setBusy(null);
    }
  };

  const submit = async (dryRun: boolean) => {
    if (!parsed) return;
    setBusy(dryRun ? "check" : "import");
    setError(undefined);
    try {
      const r = await api<ImportResult>("/api/v1/imports", {
        method: "POST",
        body: {
          entity,
          file_name: parsed.file_name,
          mapping: Object.fromEntries(Object.entries(mapping).filter(([, v]) => v)),
          rows: parsed.rows,
          dry_run: dryRun,
          duplicates,
          default_kind: entity === "customer" ? kind : undefined,
        },
      });
      setResult(r);
      if (!dryRun) {
        void history.reload();
        setParsed(null);
        setFile(null);
      }
    } catch (e) {
      setError(actionError(e, t("int.importFailed")));
    } finally {
      setBusy(null);
    }
  };

  const fieldLabel = (key: string | null) => (key ? (fields.data?.find((f) => f.key === key)?.label ?? key) : "");

  return (
    <div className="space-y-6">
      <Link href={`/crm/${plural}`} className="inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
        <ArrowLeft className="size-4" aria-hidden />
        {t(entity === "lead" ? "nav.leads" : "nav.customers")}
      </Link>
      <PageHeader
        eyebrow={t("nav.section.crm")}
        title={t(entity === "lead" ? "int.importLeads" : "int.importCustomers")}
        description={t("int.importSubtitle")}
      />
      {!access ? null : !allowed ? (
        <Alert tone="info">{t("crm.noAccess")}</Alert>
      ) : (
        <>
          <Card className="space-y-4 p-5">
            <h2 className="text-[14px] font-semibold">{t("int.step1")}</h2>
            <DropZone file={file} onFile={(f) => void choose(f)} accept={ACCEPT} hint={t("int.fileHint")} />
            {busy === "parse" && <SkeletonRows rows={2} />}
          </Card>

          {error && <Alert tone="danger">{error}</Alert>}

          {result && <ResultCard result={result} fieldLabel={fieldLabel} />}

          {parsed && fields.data && (
            <Card className="overflow-hidden">
              <div className="flex flex-col gap-1 border-b border-border px-5 py-4 sm:flex-row sm:items-center sm:justify-between">
                <h2 className="text-[14px] font-semibold">{t("int.step2")}</h2>
                <p className="text-[12.5px] text-ink-subtle">
                  {t("int.rowsFound", { n: parsed.rows.length, file: parsed.file_name })}
                </p>
              </div>
              <div className="overflow-x-auto">
                <table className="w-full min-w-[560px] text-[13px]">
                  <thead className="bg-surface-sunken/60 text-left text-[12px] text-ink-subtle">
                    <tr>
                      <th className="px-5 py-2 font-medium">{t("int.column")}</th>
                      <th className="px-3 py-2 font-medium">{t("int.sample")}</th>
                      <th className="px-5 py-2 font-medium">{t("int.importAs")}</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border">
                    {parsed.headers.map((h, i) => {
                      const sample = parsed.rows.find((r) => (r[i] ?? "").trim())?.[i] ?? "";
                      return (
                        <tr key={i}>
                          <td className="px-5 py-2.5 font-medium">{h}</td>
                          <td className="max-w-[220px] truncate px-3 py-2.5 text-ink-muted">{sample || "—"}</td>
                          <td className="px-5 py-2">
                            <Select
                              aria-label={t("int.importAsFor", { column: h })}
                              value={mapping[i] ?? ""}
                              onChange={(e) =>
                                setMapping((m) => {
                                  const n = { ...m };
                                  if (e.target.value) n[i] = e.target.value;
                                  else delete n[i];
                                  return n;
                                })
                              }
                              className="h-8 text-[13px]"
                            >
                              <option value="">{t("int.skipColumn")}</option>
                              {(fields.data ?? []).map((f) => (
                                <option key={f.key} value={f.key} disabled={used.has(f.key) && mapping[i] !== f.key}>
                                  {f.label}
                                  {f.required ? " *" : ""}
                                </option>
                              ))}
                            </Select>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
              <div className="space-y-4 border-t border-border px-5 py-4">
                {missing.length > 0 && (
                  <Alert tone="danger">{t("int.missingRequired", { fields: missing.map((f) => f.label).join(", ") })}</Alert>
                )}
                <div className="grid gap-4 sm:grid-cols-2">
                  <Field label={t("int.duplicates")} htmlFor="imp-dup" hint={t("int.duplicatesHint")}>
                    <Select id="imp-dup" value={duplicates} onChange={(e) => setDuplicates(e.target.value as "skip" | "create")}>
                      <option value="skip">{t("int.dupSkip")}</option>
                      <option value="create">{t("int.dupCreate")}</option>
                    </Select>
                  </Field>
                  {entity === "customer" && (
                    <Field label={t("int.defaultKind")} htmlFor="imp-kind" hint={t("int.defaultKindHint")}>
                      <Select id="imp-kind" value={kind} onChange={(e) => setKind(e.target.value as "individual" | "business")}>
                        <option value="individual">{t("crm.kind.individual")}</option>
                        <option value="business">{t("crm.kind.business")}</option>
                      </Select>
                    </Field>
                  )}
                </div>
                <div className="flex flex-wrap justify-end gap-2">
                  <Button variant="secondary" onClick={() => void submit(true)} disabled={!!busy || missing.length > 0}>
                    {t("int.checkRows")}
                  </Button>
                  <Button variant="primary" onClick={() => void submit(false)} disabled={!!busy || missing.length > 0}>
                    {t("int.importRows", { n: parsed.rows.length })}
                  </Button>
                </div>
              </div>
            </Card>
          )}

          <section className="space-y-3">
            <h2 className="flex items-center gap-2 text-[15px] font-semibold">
              <History className="size-4 text-ink-subtle" aria-hidden />
              {t("int.recentImports")}
            </h2>
            <Card className="overflow-hidden">
              {!history.data ? (
                <SkeletonRows rows={2} />
              ) : history.data.length === 0 ? (
                <EmptyState icon={FileSpreadsheet} title={t("int.noImports")} description={t("int.noImportsHint")} />
              ) : (
                <ul className="divide-y divide-border">
                  {history.data.map((h) => (
                    <li key={h.id} className="flex flex-col gap-1 px-5 py-3 sm:flex-row sm:items-center sm:gap-4">
                      <div className="min-w-0 flex-1">
                        <p className="truncate font-medium">{h.file_name ?? t("int.untitledFile")}</p>
                        <p className="text-[12.5px] text-ink-subtle">
                          {t(h.entity === "lead" ? "nav.leads" : "nav.customers")} · {h.created_by_name} ·{" "}
                          <time dateTime={h.created_at} title={formatDateTime(new Date(h.created_at))}>
                            {formatRelative(new Date(h.created_at))}
                          </time>
                        </p>
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        <Badge tone="success">{t("int.createdN", { n: h.created })}</Badge>
                        {h.skipped > 0 && <Badge tone="neutral">{t("int.skippedN", { n: h.skipped })}</Badge>}
                        {h.rejected > 0 && <Badge tone="danger">{t("int.rejectedN", { n: h.rejected })}</Badge>}
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </Card>
          </section>
        </>
      )}
    </div>
  );
}

function ResultCard({ result, fieldLabel }: { result: ImportResult; fieldLabel: (k: string | null) => string }) {
  const { t } = useI18n();
  const shown: ImportProblem[] = result.problems.slice(0, SHOWN_PROBLEMS);
  return (
    <Card className="p-5" data-testid="import-result">
      <div className="flex items-start gap-3">
        <CheckCircle2 className={result.rejected ? "mt-0.5 size-5 text-warning" : "mt-0.5 size-5 text-success"} aria-hidden />
        <div className="min-w-0 flex-1">
          <h2 className="text-[14px] font-semibold">{result.dry_run ? t("int.checkDone") : t("int.importDone")}</h2>
          <p className="mt-1 text-[13px] text-ink-muted">
            {result.dry_run
              ? t("int.checkSummary", { created: result.created, skipped: result.skipped, rejected: result.rejected })
              : t("int.importSummary", { created: result.created, skipped: result.skipped, rejected: result.rejected })}
          </p>
        </div>
      </div>
      {shown.length > 0 && (
        <div className="mt-4 overflow-x-auto">
          <table className="w-full min-w-[420px] text-[12.5px]">
            <thead className="text-left text-ink-subtle">
              <tr>
                <th className="py-1.5 pr-3 font-medium">{t("int.row")}</th>
                <th className="py-1.5 pr-3 font-medium">{t("int.field")}</th>
                <th className="py-1.5 font-medium">{t("int.problem")}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border">
              {shown.map((p, i) => (
                <tr key={i}>
                  <td className="py-1.5 pr-3 font-mono tabular-nums">{p.row}</td>
                  <td className="py-1.5 pr-3">{fieldLabel(p.field) || "—"}</td>
                  <td className="py-1.5">{p.message}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {result.problems.length > shown.length && (
            <p className="mt-2 text-[12.5px] text-ink-subtle">{t("int.moreProblems", { n: result.problems.length - shown.length })}</p>
          )}
        </div>
      )}
    </Card>
  );
}
