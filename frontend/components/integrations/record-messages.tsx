"use client";

import { useCallback, useEffect, useState } from "react";
import { MessageSquare } from "lucide-react";

import { textareaClass } from "@/components/integrations/secret";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { SkeletonRows } from "@/components/ui/page";
import { Select } from "@/components/ui/select";
import type { MessageChannel, MessageThread, OutboundMessage } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { fieldMessage, toFormErrors, type FormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { smsParts } from "@/lib/integrations";
import { useResource } from "@/lib/use-resource";

const tone = { queued: "warning", sending: "warning", sent: "success", failed: "danger" } as const;

/** SMS / WhatsApp messages to a lead or customer, through the company's provider. */
export function RecordMessages({
  recordType,
  recordId,
  onSent,
  className,
}: {
  recordType: "lead" | "customer";
  recordId: string;
  onSent?: () => void;
  className?: string;
}) {
  const { t, formatRelative, formatDateTime } = useI18n();
  const { api } = useCompany();
  const fetcher = useCallback(
    () => api<MessageThread>(`/api/v1/messages?record_type=${recordType}&record_id=${recordId}`),
    [api, recordType, recordId],
  );
  const { data, error, reload, setData } = useResource(fetcher);
  const [channel, setChannel] = useState<MessageChannel>("sms");
  const [to, setTo] = useState("");
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  const [errors, setErrors] = useState<FormErrors>({ fields: {} });

  useEffect(() => {
    if (!data) return;
    if (!to && data.suggested_to) setTo(data.suggested_to);
    const first = data.channels[0];
    if (first && !data.channels.includes(channel)) setChannel(first);
  }, [data, to, channel]);

  // Queued messages change state in the background; look again while any wait.
  const waiting = data?.items.some((m) => m.status === "queued" || m.status === "sending");
  useEffect(() => {
    if (!waiting) return;
    const h = window.setInterval(() => void reload(), 4000);
    return () => window.clearInterval(h);
  }, [waiting, reload]);

  if (error || !data) {
    return error ? null : (
      <Card className={className}>
        <SkeletonRows rows={2} />
      </Card>
    );
  }
  // Nothing to show to someone who can neither send nor see any messages.
  if (!data.can_send && data.items.length === 0) return null;

  const parts = smsParts(body);
  const send = async () => {
    setBusy(true);
    setErrors({ fields: {} });
    try {
      const m = await api<OutboundMessage>("/api/v1/messages", {
        method: "POST",
        body: { record_type: recordType, record_id: recordId, channel, to, body },
      });
      setData((d) => (d ? { ...d, items: [m, ...d.items] } : d));
      setBody("");
      onSent?.();
    } catch (e) {
      setErrors(toFormErrors(e, t("int.sendFailed")));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card className={cn("overflow-hidden", className)}>
      <div className="flex items-center gap-2 border-b border-border px-5 py-3">
        <MessageSquare className="size-3.5 text-ink-subtle" aria-hidden />
        <h2 className="text-[13px] font-semibold">{t("int.messages")}</h2>
      </div>
      {data.can_send &&
        (data.channels.length === 0 ? (
          <p className="px-5 py-4 text-[13px] text-ink-subtle">{t("int.noChannels")}</p>
        ) : (
          <form
            className="space-y-3 border-b border-border px-5 py-4"
            onSubmit={(e) => {
              e.preventDefault();
              void send();
            }}
          >
            {errors.form && <Alert tone="danger">{errors.form}</Alert>}
            <div className="grid gap-3 sm:grid-cols-[8rem_1fr]">
              <Field label={t("int.channelLabel")} htmlFor={`msg-ch-${recordId}`}>
                <Select id={`msg-ch-${recordId}`} value={channel} onChange={(e) => setChannel(e.target.value as MessageChannel)}>
                  {data.channels.map((c) => (
                    <option key={c} value={c}>
                      {t(`int.channel.${c}`)}
                    </option>
                  ))}
                </Select>
              </Field>
              <Field label={t("int.to")} htmlFor={`msg-to-${recordId}`} error={fieldMessage(t("int.to"), errors.fields.to)}>
                <Input id={`msg-to-${recordId}`} type="tel" placeholder="+919800000000" value={to} onChange={(e) => setTo(e.target.value)} />
              </Field>
            </div>
            <Field
              label={t("int.message")}
              htmlFor={`msg-body-${recordId}`}
              error={fieldMessage(t("int.message"), errors.fields.body)}
              hint={
                channel === "sms" && parts.parts > 0
                  ? t(parts.unicode ? "int.smsPartsUnicode" : "int.smsParts", { length: parts.length, parts: parts.parts })
                  : undefined
              }
            >
              <textarea
                id={`msg-body-${recordId}`}
                className={textareaClass}
                maxLength={1600}
                value={body}
                onChange={(e) => setBody(e.target.value)}
              />
            </Field>
            <div className="flex justify-end">
              <Button type="submit" variant="primary" size="sm" disabled={busy || !body.trim() || !to.trim()}>
                {t("int.send")}
              </Button>
            </div>
          </form>
        ))}
      {data.items.length === 0 ? (
        <p className="px-5 py-5 text-center text-[13px] text-ink-subtle">{t("int.noMessages")}</p>
      ) : (
        <ul className="divide-y divide-border">
          {data.items.map((m) => (
            <li key={m.id} className="px-5 py-3">
              <div className="flex flex-wrap items-center gap-2 text-[12px] text-ink-subtle">
                <Badge tone={tone[m.status]}>{t(`int.msgStatus.${m.status}`)}</Badge>
                <span>{t(`int.channel.${m.channel}`)}</span>
                <span className="font-mono">{m.to_number}</span>
                <span>·</span>
                <time dateTime={m.created_at} title={formatDateTime(new Date(m.created_at))}>
                  {formatRelative(new Date(m.created_at))}
                </time>
                {m.sent_by_name && <span>· {m.sent_by_name}</span>}
              </div>
              <p className="mt-1 text-[13px] whitespace-pre-wrap">{m.body}</p>
              {m.error && <p className="mt-1 text-[12.5px] text-danger">{m.error}</p>}
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
