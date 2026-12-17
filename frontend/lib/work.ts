import type { BadgeTone } from "@/components/ui/badge";

import type { ProjectStatus, TaskPriority, TaskStatus } from "./api";
import { isoDate } from "./sales";

export const TASK_STATUSES: TaskStatus[] = ["todo", "in_progress", "review", "done"];
export const TASK_PRIORITIES: TaskPriority[] = ["low", "medium", "high", "urgent"];
export const PROJECT_STATUSES: ProjectStatus[] = ["planned", "active", "on_hold", "completed", "cancelled"];
/** Project colours offered in the picker (the server accepts any #rrggbb). */
export const PROJECT_COLORS = ["#2f6f5e", "#3a5a8c", "#8c5a3a", "#7a4f8c", "#b0453a", "#9c7a1f", "#2f7f8c", "#5b6470"];

export const taskStatusTone: Record<TaskStatus, BadgeTone> = { todo: "neutral", in_progress: "info", review: "warning", done: "success" };
export const priorityTone: Record<TaskPriority, BadgeTone> = { low: "neutral", medium: "info", high: "warning", urgent: "danger" };
export const projectStatusTone: Record<ProjectStatus, BadgeTone> = {
  planned: "neutral",
  active: "info",
  on_hold: "warning",
  completed: "success",
  cancelled: "danger",
};

/** "1h 30m", "45m", "0m". */
export function formatMinutes(total: number): string {
  const m = Math.max(0, Math.round(total));
  const h = Math.floor(m / 60);
  const r = m % 60;
  if (h === 0) return `${r}m`;
  return r === 0 ? `${h}h` : `${h}h ${r}m`;
}

/**
 * Parse a duration typed by a person: "90", "1h", "1h 30m", "1:30", "1.5h",
 * "45m". Returns minutes, or null when it cannot be read.
 */
export function parseDuration(raw: string): number | null {
  const s = raw.trim().toLowerCase().replace(/\s+/g, "");
  if (!s) return null;
  let m: RegExpExecArray | null;
  if ((m = /^(\d{1,4})$/.exec(s))) return Number(m[1]);
  if ((m = /^(\d{1,2}):([0-5]\d)$/.exec(s))) return Number(m[1]) * 60 + Number(m[2]);
  if ((m = /^(\d{1,2}(?:\.\d{1,2})?)h$/.exec(s))) return Math.round(Number(m[1]) * 60);
  if ((m = /^(\d{1,4})m(?:in)?$/.exec(s))) return Number(m[1]);
  if ((m = /^(\d{1,2})h(\d{1,2})m?$/.exec(s))) return Number(m[1]) * 60 + Number(m[2]);
  return null;
}

/** Minutes between two instants, floored; used for a running timer. */
export function elapsedMinutes(startedAt: string, now = new Date()): number {
  return Math.max(0, Math.floor((now.getTime() - new Date(startedAt).getTime()) / 60000));
}

/** "hh:mm:ss" for a running timer. */
export function clock(startedAt: string, now = new Date()): string {
  const s = Math.max(0, Math.floor((now.getTime() - new Date(startedAt).getTime()) / 1000));
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(Math.floor(s / 3600))}:${p(Math.floor((s % 3600) / 60))}:${p(s % 60)}`;
}

function parseIso(iso: string): Date {
  const [y, mo, d] = iso.split("-").map(Number);
  return new Date(y!, (mo ?? 1) - 1, d ?? 1);
}

export function addDays(iso: string, n: number): string {
  const d = parseIso(iso);
  d.setDate(d.getDate() + n);
  return isoDate(d);
}

/** Whole days from a to b (b − a). */
export function daysBetween(a: string, b: string): number {
  return Math.round((parseIso(b).getTime() - parseIso(a).getTime()) / 86400000);
}

/** Monday of the ISO week containing `iso`. */
export function weekStart(iso: string): string {
  const d = parseIso(iso);
  const dow = (d.getDay() + 6) % 7;
  return addDays(iso, -dow);
}

/** The seven ISO dates of the week starting at `monday`. */
export function weekDays(monday: string): string[] {
  return Array.from({ length: 7 }, (_, i) => addDays(monday, i));
}

/**
 * The 6×7 (or 5×7) grid of a month calendar starting on Monday: ISO dates,
 * including the tail of the previous and head of the next month.
 */
export function monthGrid(year: number, month: number): string[] {
  const first = isoDate(new Date(year, month, 1));
  const last = isoDate(new Date(year, month + 1, 0));
  const start = weekStart(first);
  const end = addDays(weekStart(last), 6);
  const n = daysBetween(start, end) + 1;
  return Array.from({ length: n }, (_, i) => addDays(start, i));
}

export type GanttBar = { id: string; left: number; width: number; start: string; end: string; dated: boolean };

/**
 * Lay tasks out on a day grid. A task with only a due date is drawn as a
 * one-day bar; one with only a start date runs one day; undated ones are
 * flagged so the chart can list them separately.
 */
export function ganttRange(items: { start_date: string | null; due_date: string | null }[], milestones: string[], today: string): { from: string; to: string } {
  const dates = [today, ...milestones];
  for (const t of items) {
    if (t.start_date) dates.push(t.start_date);
    if (t.due_date) dates.push(t.due_date);
  }
  dates.sort();
  const from = weekStart(addDays(dates[0]!, -3));
  const to = addDays(weekStart(addDays(dates[dates.length - 1]!, 7)), 6);
  return { from, to };
}

export function ganttBar(t: { id: string; start_date: string | null; due_date: string | null }, from: string, dayWidth: number): GanttBar {
  const start = t.start_date ?? t.due_date;
  const end = t.due_date ?? t.start_date;
  if (!start || !end) return { id: t.id, left: 0, width: 0, start: from, end: from, dated: false };
  const s = start <= end ? start : end;
  const e = start <= end ? end : start;
  return { id: t.id, left: daysBetween(from, s) * dayWidth, width: (daysBetween(s, e) + 1) * dayWidth, start: s, end: e, dated: true };
}

/** Group time entries per ISO day (local) → total minutes. */
export function minutesByDay(entries: { started_at: string; minutes: number }[]): Map<string, number> {
  const out = new Map<string, number>();
  for (const e of entries) {
    const day = isoDate(new Date(e.started_at));
    out.set(day, (out.get(day) ?? 0) + e.minutes);
  }
  return out;
}

/** Progress as a whole percent, 0 when there is nothing to do. */
export function progress(done: number, total: number): number {
  return total > 0 ? Math.round((done / total) * 100) : 0;
}
