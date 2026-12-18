import { CalendarCheck, CheckSquare, FileClock, Stamp, Bell } from "lucide-react";

import { cn } from "@/lib/cn";

/** Only in-app paths are followed (the API stores nothing else, but check anyway). */
export function safeLink(link: string | null | undefined): string | null {
  if (!link || !link.startsWith("/") || link.startsWith("//") || link.includes("\\")) return null;
  return link;
}

const ICONS: Record<string, { icon: typeof Bell; tone: string }> = {
  "task.assigned": { icon: CheckSquare, tone: "bg-accent-soft text-accent" },
  "approval.requested": { icon: Stamp, tone: "bg-warning-soft text-warning" },
  "leave.decided": { icon: CalendarCheck, tone: "bg-success-soft text-success" },
  "document.expiring": { icon: FileClock, tone: "bg-danger-soft text-danger" },
};

export function KindIcon({ kind, className }: { kind: string; className?: string }) {
  const { icon: Icon, tone } = ICONS[kind] ?? { icon: Bell, tone: "bg-surface-sunken text-ink-muted" };
  return (
    <span className={cn("grid size-8 shrink-0 place-items-center rounded-full", tone, className)} aria-hidden>
      <Icon className="size-4" />
    </span>
  );
}

export const NOTIFICATION_KINDS = ["task.assigned", "approval.requested", "leave.decided", "document.expiring"] as const;
