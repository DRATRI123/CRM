"use client";

import { useState } from "react";
import { Check, Copy, ShieldAlert } from "lucide-react";

import { Button } from "@/components/ui/button";
import { useI18n } from "@/lib/i18n";

/** A secret shown once, with a copy button and a warning. */
export function SecretReveal({ value, label }: { value: string; label: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  return (
    <div className="space-y-3">
      <div className="flex items-start gap-2 rounded-lg border border-warning/30 bg-warning-soft px-3 py-2.5 text-[13px] text-warning">
        <ShieldAlert className="mt-0.5 size-4 shrink-0" aria-hidden />
        <p>{t("int.secretOnce")}</p>
      </div>
      <div>
        <p className="mb-1.5 text-[13px] font-medium">{label}</p>
        <div className="flex items-stretch gap-2">
          <code
            className="min-w-0 flex-1 rounded-md border border-border bg-surface-sunken px-3 py-2 font-mono text-[12.5px] break-all select-all"
            data-testid="secret"
          >
            {value}
          </code>
          <Button
            variant="secondary"
            onClick={async () => {
              try {
                await navigator.clipboard.writeText(value);
                setCopied(true);
                window.setTimeout(() => setCopied(false), 2000);
              } catch {
                /* clipboard blocked; the text is selectable */
              }
            }}
            aria-label={t("int.copy")}
          >
            {copied ? <Check className="size-4" aria-hidden /> : <Copy className="size-4" aria-hidden />}
            <span className="hidden sm:inline">{copied ? t("int.copied") : t("int.copy")}</span>
          </Button>
        </div>
      </div>
    </div>
  );
}

export const textareaClass =
  "min-h-24 w-full rounded-md border border-border bg-surface-raised px-3 py-2 text-sm text-ink placeholder:text-ink-subtle outline-none transition-[border-color,box-shadow] duration-150 hover:border-border-strong focus:border-accent focus:shadow-[0_0_0_3px_var(--ring)] aria-[invalid]:border-danger";
