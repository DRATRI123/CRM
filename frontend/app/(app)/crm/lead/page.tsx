"use client";

import { Suspense, useCallback, useEffect, useState, type ReactNode } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, ArrowRightLeft, BadgeCheck, Building2, Mail, MapPin, Pencil, Phone, Search, Trash2, UserRoundCog } from "lucide-react";

import { CustomFieldsCard } from "@/components/custom/entity-fields";
import { useMembers, useSources, useTagSuggestions } from "@/components/crm/hooks";
import { LeadSheet } from "@/components/crm/lead-sheet";
import { OwnerSelect } from "@/components/crm/owner-select";
import { ScoreRing } from "@/components/crm/score";
import { Timeline } from "@/components/crm/timeline";
import { RecordDocuments } from "@/components/documents/document-row";
import { RecordMessages } from "@/components/integrations/record-messages";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { PageHeader, SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import { Tabs } from "@/components/ui/tabs";
import type { Customer, CustomerKind, Lead, LeadStatus, Paged } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { OPEN_STATUSES, SETTABLE_STATUSES, query, scoreBand, statusTone } from "@/lib/crm";
import { toFormErrors } from "@/lib/form";
import { formatMoney } from "@/lib/hr";
import { useI18n } from "@/lib/i18n";
import { useResource } from "@/lib/use-resource";

function Row({ icon: Icon, label, children }: { icon?: typeof Mail; label: string; children: ReactNode }) {
  return (
    <div className="grid grid-cols-[120px_1fr] gap-3 py-2 text-[13px]">
      <dt className="flex items-center gap-1.5 text-ink-subtle">
        {Icon && <Icon className="size-3.5" aria-hidden />}
        {label}
      </dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </div>
  );
}

function ConvertDialog({ lead, open, onClose, onDone }: { lead: Lead; open: boolean; onClose: () => void; onDone: (customerId: string) => void }) {
  const { t } = useI18n();
  const { api, can } = useCompany();
  const [mode, setMode] = useState<"new" | "existing">("new");
  const [kind, setKind] = useState<CustomerKind>(lead.company_name ? "business" : "individual");
  const [name, setName] = useState("");
  const [search, setSearch] = useState(lead.company_name ?? "");
  const [results, setResults] = useState<Customer[]>([]);
  const [picked, setPicked] = useState<string>("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string>();

  useEffect(() => {
    if (!open || mode !== "existing" || !can("crm.customers.view")) return;
    let cancelled = false;
    const h = setTimeout(() => {
      api<Paged<Customer>>(`/api/v1/customers${query({ q: search.trim(), status: "all", per_page: 8 })}`)
        .then((p) => !cancelled && setResults(p.data.filter((c) => c.can_edit)))
        .catch(() => !cancelled && setResults([]));
    }, 250);
    return () => {
      cancelled = true;
      clearTimeout(h);
    };
  }, [api, can, open, mode, search]);

  const defaultName = kind === "business" ? (lead.company_name ?? lead.full_name) : lead.full_name;
  const submit = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const body =
        mode === "existing"
          ? { version: lead.version, customer_id: picked }
          : { version: lead.version, kind, display_name: name.trim() || undefined };
      const r = await api<{ customer_id: string }>(`/api/v1/leads/${lead.id}/convert`, { method: "POST", body });
      onDone(r.customer_id);
    } catch (e) {
      const f = toFormErrors(e);
      setError(f.form ?? Object.values(f.fields)[0]);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("crm.convert.title", { name: lead.full_name })}
      description={t("crm.convert.body")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" loading={busy} disabled={mode === "existing" && !picked} onClick={() => void submit()}>
            <BadgeCheck className="size-4" aria-hidden />
            {t("crm.convert.action")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Tabs<"new" | "existing">
          value={mode}
          onChange={setMode}
          label={t("crm.convert.mode")}
          items={[
            { key: "new", label: t("crm.convert.new") },
            { key: "existing", label: t("crm.convert.existing") },
          ]}
        />
        {mode === "new" ? (
          <>
            <Tabs<CustomerKind>
              value={kind}
              onChange={setKind}
              label={t("crm.field.kind")}
              items={[
                { key: "business", label: t("crm.kind.business") },
                { key: "individual", label: t("crm.kind.individual") },
              ]}
            />
            <Field label={t("crm.field.name")} htmlFor="cv-name" hint={kind === "business" ? t("crm.convert.contactHint") : undefined}>
              <Input id="cv-name" value={name} placeholder={defaultName} onChange={(e) => setName(e.target.value)} />
            </Field>
          </>
        ) : (
          <>
            <div className="relative">
              <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
              <Input type="search" value={search} onChange={(e) => setSearch(e.target.value)} placeholder={t("crm.customers.search")} aria-label={t("crm.customers.search")} className="pl-9" />
            </div>
            <div role="radiogroup" aria-label={t("crm.convert.existing")} className="max-h-60 space-y-1 overflow-y-auto">
              {results.length === 0 ? (
                <p className="py-4 text-center text-[13px] text-ink-subtle">{t("crm.customers.noMatches")}</p>
              ) : (
                results.map((c) => (
                  <label
                    key={c.id}
                    className={cn(
                      "flex cursor-pointer items-center gap-3 rounded-md border px-3 py-2 text-[13px]",
                      picked === c.id ? "border-accent bg-accent-soft" : "border-border hover:border-border-strong",
                    )}
                  >
                    <input type="radio" name="cv-customer" className="accent-[var(--accent)]" checked={picked === c.id} onChange={() => setPicked(c.id)} />
                    <span className="min-w-0 flex-1">
                      <span className="block truncate font-medium">{c.display_name}</span>
                      <span className="block truncate text-[12px] text-ink-subtle">{[t(`crm.kind.${c.kind}`), c.city, c.owner_name].filter(Boolean).join(" · ")}</span>
                    </span>
                  </label>
                ))
              )}
            </div>
          </>
        )}
        {error && <Alert tone="danger">{error}</Alert>}
      </div>
    </Dialog>
  );
}

function LeadView({ id }: { id: string }) {
  const { t, locale, formatDateTime } = useI18n();
  const router = useRouter();
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<Lead>(`/api/v1/leads/${id}`), [api, id]);
  const { data: lead, loading, error, reload, setData } = useResource(active ? fetcher : null);
  const sources = useSources();
  const { members, nameOf } = useMembers();
  const tags = useTagSuggestions();
  const [editing, setEditing] = useState(false);
  const [timelineVersion, setTimelineVersion] = useState(0);
  const [converting, setConverting] = useState(false);
  const [assigning, setAssigning] = useState<string | null>(null);
  const [losing, setLosing] = useState<{ status: LeadStatus; reason: string } | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string>();

  const patch = async (body: Record<string, unknown>) => {
    if (!lead) return;
    setBusy(true);
    setActionError(undefined);
    try {
      const updated = await api<Lead>(`/api/v1/leads/${lead.id}`, { method: "PATCH", body: { version: lead.version, ...body } });
      setData(() => updated);
      setLosing(null);
    } catch (e) {
      setActionError(toFormErrors(e).form ?? Object.values(toFormErrors(e).fields)[0]);
      void reload();
    } finally {
      setBusy(false);
    }
  };
  const changeStatus = (s: LeadStatus) => (s === "lost" ? setLosing({ status: s, reason: "" }) : void patch({ status: s }));

  const assign = async () => {
    if (!lead || assigning === null) return;
    setBusy(true);
    setActionError(undefined);
    try {
      const updated = await api<Lead>(`/api/v1/leads/${lead.id}/assign`, { method: "POST", body: { version: lead.version, owner_user_id: assigning || null } });
      setAssigning(null);
      // The caller may have handed the lead outside their own view.
      try {
        setData(() => updated);
        await api<Lead>(`/api/v1/leads/${lead.id}`);
      } catch {
        router.push("/crm/leads");
      }
    } catch (e) {
      setActionError(toFormErrors(e).form);
      setAssigning(null);
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!lead) return;
    setBusy(true);
    try {
      await api(`/api/v1/leads/${lead.id}`, { method: "DELETE" });
      router.push("/crm/leads");
    } catch (e) {
      setActionError(toFormErrors(e).form);
      setDeleting(false);
    } finally {
      setBusy(false);
    }
  };

  if (error) {
    return (
      <>
        <BackLink />
        <Alert tone="danger">{toFormErrors(error).form}</Alert>
      </>
    );
  }
  if (loading && !lead) {
    return (
      <Card>
        <SkeletonRows rows={4} />
      </Card>
    );
  }
  if (!lead) return null;
  const open = OPEN_STATUSES.includes(lead.status);
  const addr = [lead.address.line1, lead.address.line2, lead.address.city, lead.address.state, lead.address.postal_code, lead.address.country].filter(Boolean).join(", ");

  return (
    <>
      <BackLink />
      <PageHeader
        eyebrow={
          <span className="flex items-center gap-2">
            <Badge tone={statusTone[lead.status]}>{t(`crm.status.${lead.status}`)}</Badge>
            <span>{t(`crm.score.${scoreBand(lead.score)}`)}</span>
          </span>
        }
        title={lead.full_name}
        description={[lead.title, lead.company_name].filter(Boolean).join(" · ") || undefined}
        actions={
          <>
            {lead.can_edit && open && (
              <Button variant="primary" onClick={() => setConverting(true)}>
                <BadgeCheck className="size-4" aria-hidden />
                {t("crm.convert.action")}
              </Button>
            )}
            {lead.can_edit && (
              <Button variant="secondary" onClick={() => setEditing(true)}>
                <Pencil className="size-4" aria-hidden />
                {t("common.edit")}
              </Button>
            )}
            {lead.can_assign && (
              <Button variant="secondary" onClick={() => setAssigning(lead.owner_user_id ?? "")} disabled={!members.length}>
                <UserRoundCog className="size-4" aria-hidden />
                {t("crm.assign.action")}
              </Button>
            )}
            {lead.can_delete && (
              <Button variant="ghost" size="icon" onClick={() => setDeleting(true)} aria-label={t("crm.lead.delete")}>
                <Trash2 className="size-4" />
              </Button>
            )}
          </>
        }
      />
      {actionError && (
        <div className="mb-4">
          <Alert tone="danger">{actionError}</Alert>
        </div>
      )}
      {lead.status === "converted" && lead.converted_customer_id && (
        <div className="mb-4 flex flex-col gap-2 rounded-lg border border-success/30 bg-success-soft px-4 py-3 text-[13px] sm:flex-row sm:items-center sm:justify-between">
          <span className="flex items-center gap-2 text-success">
            <BadgeCheck className="size-4" aria-hidden />
            {t("crm.lead.convertedOn", { when: lead.converted_at ? formatDateTime(new Date(lead.converted_at)) : "" })}
          </span>
          <Link href={`/crm/customer?id=${lead.converted_customer_id}`} className="font-medium text-success underline-offset-2 hover:underline">
            {t("crm.lead.openCustomer")}
          </Link>
        </div>
      )}
      <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.6fr)]">
        <div className="space-y-5">
          <Card className="p-5">
            <div className="flex items-center gap-4">
              <ScoreRing score={lead.score} size="lg" />
              <div className="min-w-0">
                <div className="text-[13px] font-semibold">{t("crm.score.title")}</div>
                <p className="text-[12.5px] leading-5 text-ink-muted">{t("crm.score.explain")}</p>
              </div>
            </div>
            {lead.can_edit && open && (
              <div className="mt-4">
                <label htmlFor="lead-status" className="mb-1.5 block text-[12.5px] font-medium text-ink-muted">
                  {t("crm.field.status")}
                </label>
                <div className="flex flex-wrap gap-1.5" id="lead-status" role="radiogroup" aria-label={t("crm.field.status")}>
                  {SETTABLE_STATUSES.map((s) => (
                    <button
                      key={s}
                      type="button"
                      role="radio"
                      aria-checked={lead.status === s}
                      disabled={busy}
                      onClick={() => lead.status !== s && changeStatus(s)}
                      className={cn(
                        "h-8 rounded-md border px-2.5 text-[12.5px] transition-colors",
                        lead.status === s ? "border-accent bg-accent-soft font-medium text-accent" : "border-border text-ink-muted hover:border-border-strong hover:text-ink",
                      )}
                    >
                      {t(`crm.status.${s}`)}
                    </button>
                  ))}
                </div>
              </div>
            )}
            {lead.status === "lost" && lead.lost_reason && <p className="mt-3 text-[12.5px] text-ink-muted">{t("crm.lead.lostBecause", { reason: lead.lost_reason })}</p>}
          </Card>
          <Card className="p-5">
            <h2 className="mb-1 text-[13px] font-semibold">{t("crm.lead.details")}</h2>
            <dl className="divide-y divide-border">
              <Row icon={Mail} label={t("crm.field.email")}>
                {lead.email ? <a href={`mailto:${lead.email}`} className="text-accent hover:underline">{lead.email}</a> : <span className="text-ink-subtle">—</span>}
              </Row>
              <Row icon={Phone} label={t("crm.field.phone")}>
                {lead.phone ? <a href={`tel:${lead.phone.replace(/\s/g, "")}`} className="font-mono text-accent hover:underline">{lead.phone}</a> : <span className="text-ink-subtle">—</span>}
              </Row>
              <Row icon={Building2} label={t("crm.field.companyName")}>{lead.company_name ?? <span className="text-ink-subtle">—</span>}</Row>
              <Row label={t("crm.field.value")}>
                {lead.estimated_value && lead.currency ? <span className="font-mono tabular-nums">{formatMoney(locale, lead.estimated_value, lead.currency)}</span> : <span className="text-ink-subtle">—</span>}
              </Row>
              <Row label={t("crm.field.source")}>{lead.source_name ?? <span className="text-ink-subtle">—</span>}</Row>
              <Row label={t("crm.field.owner")}>
                {lead.owner_name ?? <span className="text-ink-subtle">{t("crm.owner.unassigned")}</span>}
                {lead.branch_name && <span className="text-ink-subtle"> · {lead.branch_name}</span>}
              </Row>
              <Row label={t("crm.field.tags")}>
                {lead.tags.length ? (
                  <span className="flex flex-wrap gap-1">
                    {lead.tags.map((x) => (
                      <Badge key={x}>{x}</Badge>
                    ))}
                  </span>
                ) : (
                  <span className="text-ink-subtle">—</span>
                )}
              </Row>
              <Row icon={MapPin} label={t("address.title")}>{addr || <span className="text-ink-subtle">—</span>}</Row>
              <Row label={t("crm.field.created")}>{formatDateTime(new Date(lead.created_at))}</Row>
            </dl>
            {lead.description && <p className="mt-3 border-t border-border pt-3 text-[13px] leading-6 whitespace-pre-wrap text-ink-muted">{lead.description}</p>}
          </Card>
          <CustomFieldsCard entity="lead" record={lead} />
          <RecordDocuments recordType="lead" recordId={lead.id} />
          <RecordMessages recordType="lead" recordId={lead.id} onSent={() => setTimelineVersion((v) => v + 1)} />
        </div>
        <Timeline leadId={lead.id} version={timelineVersion} canLog={lead.status !== "converted"} nameOf={nameOf} onChanged={() => void reload()} />
      </div>

      <LeadSheet open={editing} lead={lead} onClose={() => setEditing(false)} onSaved={(l) => setData(() => l)} sources={sources.data ?? []} members={members} tagSuggestions={tags} />
      <ConvertDialog lead={lead} open={converting} onClose={() => setConverting(false)} onDone={(cid) => router.push(`/crm/customer?id=${cid}`)} />
      <Dialog
        open={assigning !== null}
        onClose={() => setAssigning(null)}
        title={t("crm.assign.title")}
        description={t("crm.assign.body")}
        footer={
          <>
            <Button variant="ghost" onClick={() => setAssigning(null)}>
              {t("common.cancel")}
            </Button>
            <Button variant="primary" loading={busy} onClick={() => void assign()}>
              <ArrowRightLeft className="size-4" aria-hidden />
              {t("crm.assign.action")}
            </Button>
          </>
        }
      >
        <Field label={t("crm.field.owner")} htmlFor="assign-owner">
          <OwnerSelect id="assign-owner" value={assigning ?? ""} onChange={setAssigning} members={members} allowNone />
        </Field>
      </Dialog>
      <Dialog
        open={!!losing}
        onClose={() => setLosing(null)}
        title={t("crm.lost.title")}
        footer={
          <>
            <Button variant="ghost" onClick={() => setLosing(null)}>
              {t("common.cancel")}
            </Button>
            <Button variant="danger" loading={busy} onClick={() => void patch({ status: "lost", lost_reason: losing?.reason ?? "" })}>
              {t("crm.lost.action")}
            </Button>
          </>
        }
      >
        <Field label={t("crm.lost.reason")} htmlFor="lost-reason" hint={t("crm.lost.hint")}>
          <Select id="lost-reason-preset" aria-label={t("crm.lost.preset")} value="" onChange={(e) => e.target.value && setLosing((x) => x && { ...x, reason: e.target.value })} className="mb-2">
            <option value="">{t("crm.lost.preset")}</option>
            {(["price", "competitor", "timing", "noResponse", "notFit"] as const).map((k) => (
              <option key={k} value={t(`crm.lost.reason.${k}`)}>
                {t(`crm.lost.reason.${k}`)}
              </option>
            ))}
          </Select>
          <Input id="lost-reason" value={losing?.reason ?? ""} maxLength={500} onChange={(e) => setLosing((x) => x && { ...x, reason: e.target.value })} />
        </Field>
      </Dialog>
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        onConfirm={() => void remove()}
        title={t("crm.lead.deleteTitle", { name: lead.full_name })}
        description={t("crm.lead.deleteBody")}
        confirmLabel={t("common.delete")}
        busy={busy}
      />
    </>
  );
}

function BackLink() {
  const { t } = useI18n();
  return (
    <Link href="/crm/leads" className="mb-3 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink">
      <ArrowLeft className="size-4" aria-hidden />
      {t("nav.leads")}
    </Link>
  );
}

function LeadPageInner() {
  const id = useSearchParams().get("id");
  const { t } = useI18n();
  if (!id) return <Alert tone="danger">{t("crm.missingId")}</Alert>;
  return <LeadView id={id} />;
}

export default function LeadPage() {
  return (
    <Suspense>
      <LeadPageInner />
    </Suspense>
  );
}
