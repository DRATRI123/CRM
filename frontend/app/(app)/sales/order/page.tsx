"use client";

import { Suspense, useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { ArrowLeft, Ban, PackageCheck, Pencil, Printer } from "lucide-react";

import { DocumentEditor, type DocForm } from "@/components/sales/document-editor";
import { DocumentView } from "@/components/sales/document-view";
import { useSalesCurrency } from "@/components/sales/hooks";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { ConfirmDialog, Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { PageHeader, SkeletonRows } from "@/components/ui/page";
import type { Customer, Opportunity, SalesOrderDetail } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { emptyLine, isoDate, orderTone, toInputs } from "@/lib/sales";
import { useResource } from "@/lib/use-resource";

function BackLink() {
  const { t } = useI18n();
  return (
    <Link href="/sales/orders" className="mb-4 inline-flex items-center gap-1.5 text-[13px] text-ink-muted hover:text-ink print:hidden">
      <ArrowLeft className="size-3.5" aria-hidden />
      {t("nav.orders")}
    </Link>
  );
}

const usedLines = (f: DocForm) => f.lines.filter((l) => l.description.trim() || l.unit_price.trim());

function NewOrder() {
  const { t } = useI18n();
  const router = useRouter();
  const params = useSearchParams();
  const opportunityId = params.get("opportunity");
  const customerId = params.get("customer");
  const { api, active, can } = useCompany();
  const [form, setForm] = useState<DocForm>(() => ({ customer: null, date: isoDate(new Date()), second: "", notes: "", terms: "", lines: [emptyLine()] }));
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
      const o = await api<SalesOrderDetail>("/api/v1/sales-orders", {
        method: "POST",
        body: {
          customer_id: form.customer?.id,
          opportunity_id: opportunityId || undefined,
          order_date: form.date,
          delivery_date: form.second || undefined,
          currency: currency || undefined,
          notes: form.notes.trim() || undefined,
          lines: usedLines(form),
        },
      });
      router.replace(`/sales/order?id=${o.id}`);
    } catch (e) {
      setErrors(toFormErrors(e));
      setBusy(false);
    }
  };

  if (!can("sales.orders.create")) {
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
      <PageHeader eyebrow={t("nav.section.sales")} title={t("sales.order.new")} description={opp ? t("sales.quote.forOpportunity", { title: opp.title }) : t("sales.order.newHint")} />
      {errors.form && (
        <div className="mb-4">
          <Alert tone="danger">{errors.form}</Alert>
        </div>
      )}
      <DocumentEditor
        kind="order"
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
              {t("sales.order.confirm")}
            </Button>
          </>
        }
      />
    </>
  );
}

function OrderDetail({ id }: { id: string }) {
  const { t, formatDate } = useI18n();
  const { api, active } = useCompany();
  const fetcher = useCallback(() => api<SalesOrderDetail>(`/api/v1/sales-orders/${id}`), [api, id]);
  const { data: o, error, loading, reload, setData } = useResource(active ? fetcher : null);
  const [editing, setEditing] = useState(false);
  const [form, setForm] = useState<DocForm | null>(null);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });
  const [busy, setBusy] = useState(false);
  const [fulfilling, setFulfilling] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [reason, setReason] = useState("");

  const startEdit = () => {
    if (!o) return;
    setForm({
      customer: { id: o.customer_id, name: o.customer_name },
      date: o.order_date,
      second: o.delivery_date ?? "",
      notes: o.notes ?? "",
      terms: "",
      lines: toInputs(o.lines),
    });
    setErrors({ fields: {} });
    setEditing(true);
  };

  const save = async () => {
    if (!o || !form) return;
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const updated = await api<SalesOrderDetail>(`/api/v1/sales-orders/${o.id}`, {
        method: "PATCH",
        body: { version: o.version, delivery_date: form.second || null, notes: form.notes.trim() || null, lines: usedLines(form) },
      });
      setData(() => updated);
      setEditing(false);
    } catch (e) {
      setErrors(toFormErrors(e));
    } finally {
      setBusy(false);
    }
  };

  const setStatus = async (status: "fulfilled" | "cancelled") => {
    if (!o) return;
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const updated = await api<SalesOrderDetail>(`/api/v1/sales-orders/${o.id}/status`, {
        method: "POST",
        body: { version: o.version, status, reason: status === "cancelled" ? reason.trim() : undefined },
      });
      setData(() => updated);
      setFulfilling(false);
      setCancelling(false);
      setReason("");
    } catch (e) {
      const fe = toFormErrors(e);
      setErrors(fe);
      if (!fe.fields.reason) {
        setFulfilling(false);
        setCancelling(false);
        void reload();
      }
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
  if (loading && !o) {
    return (
      <Card>
        <SkeletonRows rows={5} />
      </Card>
    );
  }
  if (!o) return null;
  const day = (iso: string) => formatDate(new Date(`${iso}T00:00:00`));

  return (
    <>
      <BackLink />
      <div className="print:hidden">
        <PageHeader
          eyebrow={
            <span className="flex flex-wrap items-center gap-2">
              <Badge tone={orderTone[o.status]}>{t(`sales.order.status.${o.status}`)}</Badge>
              {o.quotation_id && (
                <Link href={`/sales/quote?id=${o.quotation_id}`} className="font-mono text-accent hover:underline">
                  {o.quotation_number}
                </Link>
              )}
              {o.opportunity_id && (
                <Link href={`/sales/opportunity?id=${o.opportunity_id}`} className="text-accent hover:underline">
                  {o.opportunity_title}
                </Link>
              )}
            </span>
          }
          title={o.number}
          description={o.customer_name}
          actions={
            !editing && (
              <>
                {o.can_edit && (
                  <>
                    <Button variant="primary" onClick={() => setFulfilling(true)}>
                      <PackageCheck className="size-4" aria-hidden />
                      {t("sales.order.fulfil")}
                    </Button>
                    <Button variant="secondary" onClick={startEdit}>
                      <Pencil className="size-4" aria-hidden />
                      {t("common.edit")}
                    </Button>
                    <Button variant="secondary" onClick={() => setCancelling(true)}>
                      <Ban className="size-4" aria-hidden />
                      {t("sales.order.cancel")}
                    </Button>
                  </>
                )}
                <Button variant="secondary" onClick={() => window.print()} aria-label={t("sales.doc.print")}>
                  <Printer className="size-4" aria-hidden />
                  <span className="hidden sm:inline">{t("sales.doc.print")}</span>
                </Button>
              </>
            )
          }
        />
        {errors.form && (
          <div className="mb-4">
            <Alert tone="danger">{errors.form}</Alert>
          </div>
        )}
        {o.status === "cancelled" && o.cancel_reason && (
          <div className="mb-4">
            <Alert tone="info">{t("sales.order.cancelledBecause", { reason: o.cancel_reason })}</Alert>
          </div>
        )}
      </div>
      {editing && form ? (
        <DocumentEditor
          kind="order"
          form={form}
          onChange={setForm}
          currency={o.currency}
          errors={errors.fields}
          customerLocked
          dateLocked
          footer={
            <>
              <Button variant="ghost" onClick={() => setEditing(false)}>
                {t("common.cancel")}
              </Button>
              <Button variant="primary" onClick={() => void save()} loading={busy}>
                {t("common.save")}
              </Button>
            </>
          }
        />
      ) : (
        <DocumentView
          kind="order"
          number={o.number}
          dates={[
            { label: t("sales.field.orderDate"), value: day(o.order_date) },
            ...(o.delivery_date ? [{ label: t("sales.field.deliveryDate"), value: day(o.delivery_date) }] : []),
            ...(o.quotation_number ? [{ label: t("sales.doc.quoteRef"), value: o.quotation_number }] : []),
            ...(o.fulfilled_at ? [{ label: t("sales.field.fulfilledAt"), value: formatDate(new Date(o.fulfilled_at)) }] : []),
          ]}
          billTo={o.bill_to}
          lines={o.lines}
          currency={o.currency}
          totals={o}
          notes={o.notes}
        />
      )}

      <ConfirmDialog
        open={fulfilling}
        onClose={() => setFulfilling(false)}
        onConfirm={() => void setStatus("fulfilled")}
        title={t("sales.order.fulfil")}
        description={t("sales.order.fulfilConfirm", { number: o.number })}
        confirmLabel={t("sales.order.fulfil")}
        busy={busy}
      />
      <Dialog
        open={cancelling}
        onClose={() => setCancelling(false)}
        title={t("sales.order.cancel")}
        description={t("sales.order.cancelHint", { number: o.number })}
        footer={
          <>
            <Button variant="ghost" onClick={() => setCancelling(false)}>
              {t("common.back")}
            </Button>
            <Button variant="danger" onClick={() => void setStatus("cancelled")} loading={busy} disabled={!reason.trim()}>
              {t("sales.order.cancelConfirm")}
            </Button>
          </>
        }
      >
        <Field label={t("sales.order.cancelReason")} htmlFor="cancel-reason" error={fieldMessage(t("sales.order.cancelReason"), errors.fields.reason)}>
          <textarea
            id="cancel-reason"
            rows={3}
            maxLength={500}
            value={reason}
            onChange={(e) => setReason(e.target.value)}
            className="w-full rounded-md border border-border bg-surface-raised px-3 py-2 text-sm outline-none focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]"
          />
        </Field>
      </Dialog>
    </>
  );
}

function OrderRouter() {
  const id = useSearchParams().get("id");
  return id ? <OrderDetail key={id} id={id} /> : <NewOrder />;
}

export default function OrderPage() {
  return (
    <Suspense>
      <OrderRouter />
    </Suspense>
  );
}
