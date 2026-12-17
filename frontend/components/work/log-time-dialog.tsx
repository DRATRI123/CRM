"use client";

import { useCallback, useState, type FormEvent } from "react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Alert, Field } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import type { TaskPage, TimeEntry } from "@/lib/api";
import { query } from "@/lib/crm";
import { useResource } from "@/lib/use-resource";
import { useCompany } from "@/lib/company";
import { toFormErrors } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { isoDate } from "@/lib/sales";
import { parseDuration } from "@/lib/work";

/** Log time worked by hand. */
export function LogTimeDialog({ open, taskId, onClose, onLogged }: { open: boolean; taskId?: string; onClose: () => void; onLogged: () => void }) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [picked, setPicked] = useState("");
  // Without a fixed task, offer the caller's own tasks, most recent first.
  const fetcher = useCallback(() => api<TaskPage>(`/api/v1/tasks${query({ assignee: "me", status: "all", sort: "recent", per_page: 100 })}`), [api]);
  const mine = useResource(open && !taskId ? fetcher : null);
  const target = taskId ?? picked;
  const [date, setDate] = useState(() => isoDate(new Date()));
  const [duration, setDuration] = useState("");
  const [note, setNote] = useState("");
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [form, setForm] = useState<string>();
  const [busy, setBusy] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const minutes = parseDuration(duration);
    if (!target) {
      setErrors({ task_id: t("work.time.pickTask") });
      return;
    }
    if (minutes === null || minutes <= 0) {
      setErrors({ minutes: t("work.field.estimateInvalid") });
      return;
    }
    setBusy(true);
    setErrors({});
    setForm(undefined);
    try {
      await api<TimeEntry>("/api/v1/time-entries", { method: "POST", body: { task_id: target, date, minutes, note: note || undefined } });
      setDuration("");
      setNote("");
      onLogged();
      onClose();
    } catch (ex) {
      const f = toFormErrors(ex);
      setErrors(f.fields);
      setForm(f.form);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={t("work.time.logTitle")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button type="submit" form="log-form" variant="primary" loading={busy}>
            {t("work.time.log")}
          </Button>
        </>
      }
    >
      <form id="log-form" onSubmit={submit} noValidate className="grid gap-4 sm:grid-cols-2">
        {form && (
          <div className="sm:col-span-2">
            <Alert tone="danger">{form}</Alert>
          </div>
        )}
        {!taskId && (
          <Field label={t("work.time.task")} htmlFor="l-task" error={errors.task_id} className="sm:col-span-2">
            <Select id="l-task" value={picked} onChange={(e) => setPicked(e.target.value)} invalid={!!errors.task_id}>
              <option value="">{t("work.time.pickTask")}</option>
              {(mine.data?.data ?? []).map((x) => (
                <option key={x.id} value={x.id}>
                  {x.key ? `${x.key} · ` : ""}
                  {x.title}
                </option>
              ))}
            </Select>
          </Field>
        )}
        <Field label={t("work.time.date")} htmlFor="l-date" error={errors.date ?? errors.started_at}>
          <Input id="l-date" type="date" value={date} max={isoDate(new Date())} onChange={(e) => setDate(e.target.value)} />
        </Field>
        <Field label={t("work.time.duration")} htmlFor="l-dur" error={errors.minutes} hint={t("work.field.estimateHint")}>
          <Input id="l-dur" value={duration} onChange={(e) => setDuration(e.target.value)} placeholder="1h 30m" className="font-mono" autoFocus invalid={!!errors.minutes} />
        </Field>
        <Field label={t("work.time.note")} htmlFor="l-note" error={errors.note} className="sm:col-span-2">
          <Input id="l-note" value={note} onChange={(e) => setNote(e.target.value)} maxLength={500} />
        </Field>
      </form>
    </Dialog>
  );
}

