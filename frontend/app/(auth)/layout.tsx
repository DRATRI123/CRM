"use client";

import type { ReactNode } from "react";
import { Moon, Sun } from "lucide-react";

import { Button } from "@/components/ui/button";
import { LOCALES, useI18n, type Locale } from "@/lib/i18n";
import { useTheme } from "@/lib/theme";

export default function AuthLayout({ children }: { children: ReactNode }) {
  const { t, locale, setLocale } = useI18n();
  const { resolved, toggle } = useTheme();
  return (
    <div className="relative flex min-h-dvh flex-col">
      {/* Quiet ledger-rule backdrop */}
      <div
        aria-hidden
        className="pointer-events-none absolute inset-0 opacity-[0.5] [background-image:repeating-linear-gradient(to_bottom,transparent_0,transparent_31px,var(--border)_31px,var(--border)_32px)] [mask-image:radial-gradient(ellipse_at_top,black,transparent_70%)]"
      />
      <header className="relative flex items-center justify-between px-5 py-4">
        <div className="flex items-center gap-2.5">
          <div className="grid size-7 place-items-center rounded-md bg-ink text-canvas">
            <svg viewBox="0 0 16 16" className="size-4" aria-hidden>
              <rect x="3" y="4" width="10" height="1.6" rx=".8" fill="currentColor" />
              <rect x="3" y="7.2" width="7" height="1.6" rx=".8" fill="currentColor" />
              <rect x="3" y="10.4" width="4" height="1.6" rx=".8" fill="var(--saffron)" />
            </svg>
          </div>
          <span className="text-[14px] font-semibold tracking-[-0.01em]">{t("app.name")}</span>
        </div>
        <div className="flex items-center gap-1">
          <label className="sr-only" htmlFor="auth-locale">
            {t("shell.language")}
          </label>
          <select
            id="auth-locale"
            value={locale}
            onChange={(e) => setLocale(e.target.value as Locale)}
            className="h-9 cursor-pointer rounded-md bg-transparent px-2 text-[13px] text-ink-muted outline-none hover:bg-surface-sunken"
          >
            {LOCALES.map((l) => (
              <option key={l} value={l}>
                {t(`lang.${l}`)}
              </option>
            ))}
          </select>
          <Button variant="ghost" size="icon" onClick={toggle} aria-label={t(resolved === "dark" ? "shell.theme.light" : "shell.theme.dark")}>
            {resolved === "dark" ? <Sun className="size-4" /> : <Moon className="size-4" />}
          </Button>
        </div>
      </header>
      <main className="relative flex flex-1 items-start justify-center px-4 pt-[6vh] pb-16">
        <div className="animate-pop-in w-full max-w-[400px] rounded-xl border border-border bg-surface p-7 shadow-pop">{children}</div>
      </main>
    </div>
  );
}
