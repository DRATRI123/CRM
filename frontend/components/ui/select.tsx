import { forwardRef, type SelectHTMLAttributes } from "react";
import { ChevronDown } from "lucide-react";

import { cn } from "@/lib/cn";

/** Native select (best mobile behaviour and accessibility) in the Ledger style. */
export const Select = forwardRef<HTMLSelectElement, SelectHTMLAttributes<HTMLSelectElement> & { invalid?: boolean }>(
  function Select({ className, invalid, children, ...props }, ref) {
    return (
      <div className="relative">
        <select
          ref={ref}
          aria-invalid={invalid || undefined}
          className={cn(
            "h-9 w-full cursor-pointer appearance-none rounded-md border border-border bg-surface-raised pr-8 pl-3 text-sm text-ink outline-none",
            "transition-[border-color,box-shadow] duration-150 hover:border-border-strong focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]",
            "aria-[invalid]:border-danger disabled:cursor-not-allowed disabled:opacity-60",
            className,
          )}
          {...props}
        >
          {children}
        </select>
        <ChevronDown className="pointer-events-none absolute top-1/2 right-2.5 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
      </div>
    );
  },
);
