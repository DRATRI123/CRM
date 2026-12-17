"use client";

import { useEffect, useId, useRef, type ReactNode } from "react";
import { X } from "lucide-react";

import { cn } from "@/lib/cn";
import { useI18n } from "@/lib/i18n";

import { Button } from "./button";

/**
 * Native <dialog> as a modal: focus is trapped, Esc closes, the page behind is inert.
 * `side` renders it as a sheet sliding in from the right (forms); otherwise centered (confirmations).
 */
export function Dialog({
  open,
  onClose,
  title,
  description,
  children,
  footer,
  side = false,
  className,
}: {
  open: boolean;
  onClose: () => void;
  title: string;
  description?: string;
  children?: ReactNode;
  footer?: ReactNode;
  side?: boolean;
  className?: string;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const { t } = useI18n();

  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) d.showModal();
    else if (!open && d.open) d.close();
  }, [open]);

  return (
    <dialog
      ref={ref}
      aria-labelledby={titleId}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      onClick={(e) => e.target === ref.current && onClose()}
      className={cn(
        "bg-surface-raised p-0 text-ink shadow-pop backdrop:bg-ink/35 backdrop:backdrop-blur-[2px]",
        side
          ? "fixed inset-0 m-0 ml-auto h-dvh max-h-dvh w-full max-w-[520px] border-l border-border animate-sheet-in"
          : "m-auto w-[calc(100%-2rem)] max-w-[440px] rounded-xl border border-border animate-pop-in",
        className,
      )}
    >
      {open && (
        <div className={cn("flex flex-col", side && "h-full")}>
          <div className="flex items-start justify-between gap-4 border-b border-border px-5 py-4">
            <div className="min-w-0">
              <h2 id={titleId} className="text-[16px] font-semibold tracking-[-0.01em]">
                {title}
              </h2>
              {description && <p className="mt-1 text-[13px] leading-5 text-ink-muted">{description}</p>}
            </div>
            <Button variant="ghost" size="icon" className="-mr-2 -mt-1 shrink-0" onClick={onClose} aria-label={t("common.close")}>
              <X className="size-4" />
            </Button>
          </div>
          <div className={cn("px-5 py-5", side && "flex-1 overflow-y-auto")}>{children}</div>
          {footer && <div className="flex items-center justify-end gap-2 border-t border-border px-5 py-3.5">{footer}</div>}
        </div>
      )}
    </dialog>
  );
}

/** "Are you sure?" with a destructive primary action. */
export function ConfirmDialog({
  open,
  onClose,
  onConfirm,
  title,
  description,
  confirmLabel,
  busy,
  error,
}: {
  open: boolean;
  onClose: () => void;
  onConfirm: () => void;
  title: string;
  description: string;
  confirmLabel: string;
  busy?: boolean;
  error?: string;
}) {
  const { t } = useI18n();
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={title}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="danger" onClick={onConfirm} loading={busy}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      <p className="text-[13.5px] leading-6 text-ink-muted">{description}</p>
      {error && <p className="mt-3 text-[13px] text-danger" role="alert">{error}</p>}
    </Dialog>
  );
}
