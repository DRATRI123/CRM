import type { HTMLAttributes } from "react";

import { cn } from "@/lib/cn";

export function Kbd({ className, ...props }: HTMLAttributes<HTMLElement>) {
  return (
    <kbd
      className={cn(
        "inline-flex h-5 min-w-5 items-center justify-center rounded-[5px] border border-border bg-surface-raised px-1",
        "font-mono text-[11px] text-ink-subtle shadow-[0_1px_0_var(--border)]",
        className,
      )}
      {...props}
    />
  );
}
