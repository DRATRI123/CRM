import { forwardRef, type InputHTMLAttributes } from "react";

import { cn } from "@/lib/cn";

export const Input = forwardRef<HTMLInputElement, InputHTMLAttributes<HTMLInputElement> & { invalid?: boolean }>(
  function Input({ className, invalid, ...props }, ref) {
    return (
      <input
        ref={ref}
        aria-invalid={invalid || undefined}
        className={cn(
          "h-9 w-full rounded-md border border-border bg-surface-raised px-3 text-sm text-ink placeholder:text-ink-subtle",
          "transition-[border-color,box-shadow] duration-150 outline-none",
          "hover:border-border-strong focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)]",
          "aria-[invalid]:border-danger aria-[invalid]:focus:shadow-[0_0_0_3px_color-mix(in_oklab,var(--danger)_35%,transparent)]",
          "disabled:cursor-not-allowed disabled:opacity-60",
          className,
        )}
        {...props}
      />
    );
  },
);
