"use client";

import { useState } from "react";
import Link from "next/link";
import { Play, Square } from "lucide-react";

import { Button } from "@/components/ui/button";
import type { TimeEntry } from "@/lib/api";
import { useCompany } from "@/lib/company";
import { actionError } from "@/lib/form";
import { useI18n } from "@/lib/i18n";
import { clock } from "@/lib/work";

import { useNow } from "./hooks";

/** Start or stop the timer on one task. */
export function TimerButton({
  taskId,
  running,
  onChange,
  onError,
  size = "sm",
}: {
  taskId: string;
  running: TimeEntry | null;
  onChange: () => void | Promise<void>;
  onError?: (msg: string) => void;
  size?: "sm" | "md";
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const [busy, setBusy] = useState(false);
  const mine = running?.task_id === taskId;
  const now = useNow(mine);
  const act = async () => {
    setBusy(true);
    try {
      if (mine) await api<TimeEntry>("/api/v1/timer/stop", { method: "POST", body: {} });
      else await api<TimeEntry>(`/api/v1/tasks/${taskId}/timer`, { method: "POST", body: {} });
      await onChange();
    } catch (ex) {
      onError?.(actionError(ex, t("work.timer.failed")));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Button variant={mine ? "primary" : "secondary"} size={size} onClick={act} loading={busy} aria-pressed={mine}>
      {mine ? <Square className="size-3.5" aria-hidden /> : <Play className="size-3.5" aria-hidden />}
      {mine ? <span className="font-mono tabular-nums">{clock(running.started_at, now)}</span> : t("work.timer.start")}
    </Button>
  );
}

/** A slim banner for the running timer, with a stop button. */
export function RunningTimer({ entry, onStopped }: { entry: TimeEntry; onStopped: () => void | Promise<void> }) {
  const { t } = useI18n();
  const now = useNow(true);
  return (
    <div className="flex flex-wrap items-center gap-3 rounded-lg border border-accent/40 bg-accent-soft/40 px-4 py-3" role="status">
      <span className="relative flex size-2.5" aria-hidden>
        <span className="absolute inline-flex size-full animate-ping rounded-full bg-accent opacity-60" />
        <span className="relative inline-flex size-2.5 rounded-full bg-accent" />
      </span>
      <div className="min-w-0 flex-1">
        <p className="text-[12px] text-ink-subtle">{t("work.timer.running")}</p>
        <Link href={`/work/task?id=${entry.task_id}`} className="block truncate text-[14px] font-medium hover:underline">
          {entry.task_key && <span className="mr-1.5 font-mono text-[12.5px] text-ink-muted">{entry.task_key}</span>}
          {entry.task_title}
        </Link>
      </div>
      <span className="font-mono text-[20px] font-semibold tabular-nums">{clock(entry.started_at, now)}</span>
      <TimerButton taskId={entry.task_id} running={entry} onChange={onStopped} />
    </div>
  );
}
