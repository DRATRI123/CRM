"use client";

import { Suspense, useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, Check, FileSignature, Pencil, Printer, Send, ShoppingCart, Trash2, Undo2, X } from "lucide-react";

import { DocumentEditor, type DocForm } from "@/components/sales/document-editor";
import { DocumentView } from "@/components/sales/document-view";
import { useSalesCurrency } from "@/components/sales/hooks";
import { Badge } from "@/components/ui/badge";
import { Button, buttonClass } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert } from "@/components/ui/field";
import { PageHeader, SkeletonRows } from "@/components/ui/page";
import type { Customer, Opportunity, OrderCreated, QuotationDetail } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { emptyLine, isoDate, quoteState, quoteTone, toInputs } from "@/lib/sales";
import { useResource } from "@/lib/use-resource";

function BackLink() {
  const { t } = useI18n();
  return (
    <Link href="/sales/quotes" className="mb-4 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink print:hidden">
      <ArrowLeft className="size-3.5" aria-hidden />
      {t("nav.quotes")}
    </Link>
  );
}

const plusDays = (d: number) => isoDate(new Date(Date.now() + d * 86_400_000));

function blankForm(): DocForm {
  return { customer: null, date: isoDate(new Date()), second: plusDays(30), notes: "", terms: "", lines: [emptyLine()] };
}

function fromQuote(q: QuotationDetail): DocForm {
  return {
    customer: { id: q.customer_id, name: q.customer_name },
    date: q.issue_date,
    second: q.valid_until,
    notes: q.notes ?? "",
    terms: q.terms ?? "",
    lines: q.lines.length ? toInputs(q.lines) : [emptyLine()],
  };
}

/** Lines that are entirely blank are dropped rather than rejected. */
const usedLines = (f: DocForm) => f.lines.filter((l) => l.description.trim() || l.unit_price.trim());

function NewQuote() {
  const { t } = useI18n();
  const router = useRouter();
  const params = useSearchParams();
  const opportunityId = params.get("opportunity");
  const customerId = params.get("customer");
  const { api, active, can } = useCompany();
  const [form, setForm] = useState<DocForm>(blankForm);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [opp, setOpp] = useState<Opportunity | null>(null);
  const fallbackCurrency = useSalesCurrency(!opportunityId);

  useEffect(() => {
    if (!active) return;
    let live = true;
    if (opportunityId) {
      api<Opportunity>(`/api/v1/opportunities/${opportunityId}`)
        .then((o) => {
          if (!live) return;
          setOpp(o);
          setForm((f) => ({
            ...f,
            customer: o.customer_id ? { id: o.customer_id, name: o.customer_name ?? "" } : f.customer,
            lines: [{ ...emptyLine(), description: o.title, unit_price: o.amount === "0.00" ? "" : o.amount }],
          }));
        })
        .catch((e) => live && setErrors(toFormErrors(e)));
    } else if (customerId) {
      api<Customer>(`/api/v1/customers/${customerId}`)
        .then((c) => live && setForm((f) => ({ ...f, customer: { id: c.id, name: c.display_name } })))
        .catch(() => undefined);
    }
    return () => {
      live = false;
    };
  }, [api, active, opportunityId, customerId]);

  const currency = opp?.currency ?? fallbackCurrency ?? "";

  const save = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const q = await api<QuotationDetail>("/api/v1/quotations", {
        method: "POST",
        body: {
          customer_id: form.customer?.id,
          opportunity_id: opportunityId || undefined,
          issue_date: form.date,
          valid_until: form.second,
          currency: currency || undefined,
          notes: form.notes.trim() || undefined,
          terms: form.terms.trim() || undefined,
          lines: usedLines(form),
        },
      });
      router.replace(`/sales/quote?id=${q.id}`);
    } catch (e) {
      setErrors(toFormErrors(e));
      setBusy(false);
    }
  };

  if (!can("sales.quotes.create")) {
    return (
      <>
        <BackLink />
        <Alert tone="info">{t("sales.noAccess")}</Alert>
      </>
    );
  }
  return (
    <>
      <BackLink />
      <PageHeader eyebrow={t("nav.section.sales")} title={t("sales.quote.new")} description={opp ? t("sales.quote.forOpportunity", { title: opp.title }) : t("sales.quote.newHint")} />
      {errors.form && (
        <div className="mb-4">
          <Alert tone="danger">{errors.form}</Alert>
        </div>
      )}
      <DocumentEditor
        kind="quotation"
        form={form}
        onChange={setForm}
        currency={currency}
        errors={errors.fields}
        customerLocked={!!opp?.customer_id}
        footer={
          <>
            <Button variant="ghost" onClick={() => router.back()}>
              {t("common.cancel")}
            </Button>
            <Button variant="primary" onClick={() => void save()} loading={busy} disabled={!form.customer}>
              {t("sales.quote.saveDraft")}
            </Button>
          </>
        }
      />
    </>
  );
}

function QuoteDetail({ id }: { id: string }) {
  const { t, formatDate } = useI18n();
  const router = useRouter();
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<QuotationDetail>(`/api/v1/quotations/${id}`), [api, id]);
  const { data: q, error, loading, reload, setData } = useResource(active ? fetcher : null);
  const [editing, setEditing] = useState(false);
  const [form, setForm] = useState<DocForm>(blankForm);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [converting, setConverting] = useState(false);
  const [winOpportunity, setWinOpportunity] = useState(true);

  const fail = (e: unknown) => {
    setErrors(toFormErrors(e));
    void reload();
  };

  const startEdit = () => {
    if (!q) return;
    setForm(fromQuote(q));
    setErrors({ fields: {} });
    setEditing(true);
  };

  const save = async () => {
    if (!q) return;
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const updated = await api<QuotationDetail>(`/api/v1/quotations/${q.id}`, {
        method: "PATCH",
        body: {
          version: q.version,
          customer_id: q.opportunity_id ? undefined : form.customer?.id,
          issue_date: form.date,
          valid_until: form.second,
          notes: form.notes.trim() || null,
          terms: form.terms.trim() || null,
          lines: usedLines(form),
        },
      });
      setData(() => updated);
      setEditing(false);
    } catch (e) {
      setErrors(toFormErrors(e));
    } finally {
      setBusy(false);
    }
  };

  const setStatus = async (status: "sent" | "accepted" | "declined" | "draft") => {
    if (!q) return;
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const updated = await api<QuotationDetail>(`/api/v1/quotations/${q.id}/status`, { method: "POST", body: { version: q.version, status } });
      setData(() => updated);
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const convert = async () => {
    if (!q) return;
    setBusy(true);
    try {
      const created = await api<OrderCreated>(`/api/v1/quotations/${q.id}/order`, {
        method: "POST",
        body: { version: q.version, win_opportunity: winOpportunity },
      });
      router.push(`/sales/order?id=${created.order_id}`);
    } catch (e) {
      setConverting(false);
      fail(e);
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!q) return;
    setBusy(true);
    try {
      await api(`/api/v1/quotations/${q.id}`, { method: "DELETE" });
      router.push("/sales/quotes");
    } catch (e) {
      setDeleting(false);
      fail(e);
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
  if (loading && !q) {
    return (
      <Card>
        <SkeletonRows rows={5} />
      </Card>
    );
  }
  if (!q) return null;
  const state = quoteState(q);
  const day = (iso: string) => formatDate(new Date(`${iso}T00:00:00`));
  const fieldErrors = Object.values(errors.fields);

  return (
    <>
      <BackLink />
      <div className="print:hidden">
        <PageHeader
          eyebrow={
            <span className="flex items-center gap-2">
              <Badge tone={quoteTone[state]}>{t(`sales.quote.status.${state}`)}</Badge>
              {q.opportunity_id && (
                <Link href={`/sales/opportunity?id=${q.opportunity_id}`} className="text-accent hover:underline">
                  {q.opportunity_title}
                </Link>
              )}
            </span>
          }
          title={q.number}
          description={q.customer_name}
          actions={
            !editing && (
              <>
                {q.can_edit && q.status === "draft" && (
                  <>
                    <Button variant="primary" onClick={() => void setStatus("sent")} loading={busy} disabled={!q.lines.length}>
                      <Send className="size-4" aria-hidden />
                      {t("sales.quote.markSent")}
                    </Button>
                    <Button variant="secondary" onClick={startEdit}>
                      <Pencil className="size-4" aria-hidden />
                      {t("common.edit")}
                    </Button>
                  </>
                )}
                {q.can_edit && q.status === "sent" && (
                  <>
                    {!q.expired && (
                      <Button variant="primary" onClick={() => void setStatus("accepted")} loading={busy}>
                        <Check className="size-4" aria-hidden />
                        {t("sales.quote.accept")}
                      </Button>
                    )}
                    <Button variant="secondary" onClick={() => void setStatus("declined")} disabled={busy}>
                      <X className="size-4" aria-hidden />
                      {t("sales.quote.decline")}
                    </Button>
                  </>
                )}
                {q.can_edit && (q.status === "sent" || q.status === "declined") && (
                  <Button variant="secondary" onClick={() => void setStatus("draft")} disabled={busy}>
                    <Undo2 className="size-4" aria-hidden />
                    {t("sales.quote.revise")}
                  </Button>
                )}
                {q.can_convert && q.status === "accepted" && !q.order_id && (
                  <Button variant="primary" onClick={() => setConverting(true)}>
                    <ShoppingCart className="size-4" aria-hidden />
                    {t("sales.quote.toOrder")}
                  </Button>
                )}
                {q.order_id && (
                  <Link href={`/sales/order?id=${q.order_id}`} className={buttonClass()}>
                    <FileSignature className="size-4" aria-hidden />
                    {q.order_number}
                  </Link>
                )}
                <Button variant="secondary" onClick={() => window.print()} aria-label={t("sales.doc.print")}>
                  <Printer className="size-4" aria-hidden />
                  <span className="hidden sm:inline">{t("sales.doc.print")}</span>
                </Button>
                {q.can_delete && q.status === "draft" && (
                  <Button variant="ghost" size="icon" onClick={() => setDeleting(true)} aria-label={t("sales.quote.delete")}>
                    <Trash2 className="size-4" />
                  </Button>
                )}
              </>
            )
          }
        />
        {errors.form && (
          <div className="mb-4">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        {!editing && fieldErrors.length > 0 && (
          <div className="mb-4">
            <Alert tone="danger">{fieldErrors.join(" ")}</Alert>
          </div>
        )}
        {q.expired && q.status !== "accepted" && q.status !== "declined" && (
          <div className="mb-4">
            <Alert tone="info">{t("sales.quote.expiredHint", { date: day(q.valid_until) })}</Alert>
          </div>
        )}
      </div>
      {editing ? (
        <DocumentEditor
          kind="quotation"
          form={form}
          onChange={setForm}
          currency={q.currency}
          errors={errors.fields}
          customerLocked={!!q.opportunity_id}
          footer={
            <>
              <Button variant="ghost" onClick={() => setEditing(false)}>
                {t("common.cancel")}
              </Button>
              <Button variant="primary" onClick={() => void save()} loading={busy} disabled={!form.customer}>
                {t("common.save")}
              </Button>
            </>
          }
        />
      ) : (
        <DocumentView
          kind="quotation"
          number={q.number}
          dates={[
            { label: t("sales.field.issueDate"), value: day(q.issue_date) },
            { label: t("sales.field.validUntil"), value: day(q.valid_until) },
            ...(q.owner_name ? [{ label: t("sales.doc.preparedBy"), value: q.owner_name }] : []),
          ]}
          billTo={q.bill_to}
          lines={q.lines}
          currency={q.currency}
          totals={q}
          notes={q.notes}
          terms={q.terms}
        />
      )}

      <Dialog
        open={converting}
        onClose={() => setConverting(false)}
        title={t("sales.quote.toOrder")}
        description={t("sales.quote.toOrderHint", { number: q.number })}
        footer={
          <>
            <Button variant="ghost" onClick={() => setConverting(false)}>
              {t("common.cancel")}
            </Button>
            <Button variant="primary" onClick={() => void convert()} loading={busy}>
              {t("sales.quote.toOrderConfirm")}
            </Button>
          </>
        }
      >
        {q.opportunity_id && (
          <label className="flex items-start gap-2 text-[13.5px]">
            <input type="checkbox" className="mt-0.5 size-4 accent-[var(--accent)]" checked={winOpportunity} onChange={(e) => setWinOpportunity(e.target.checked)} />
            <span>{t("sales.quote.winOpportunity", { title: q.opportunity_title ?? "" })}</span>
          </label>
        )}
      </Dialog>
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        onConfirm={() => void remove()}
        title={t("sales.quote.delete")}
        description={t("sales.quote.deleteConfirm", { number: q.number })}
        confirmLabel={t("common.delete")}
        busy={busy}
      />
    </>
  );
}

function QuoteRouter() {
  const id = useSearchParams().get("id");
  return id ? <QuoteDetail key={id} id={id} /> : <NewQuote />;
}

export default function QuotePage() {
  return (
    <Suspense>
      <QuoteRouter />
    </Suspense>
  );
}
