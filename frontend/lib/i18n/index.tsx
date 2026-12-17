"use client";

import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

import { en, type MessageKey, type Messages } from "./en";
import { gu } from "./gu";
import { hi } from "./hi";

export const LOCALES = ["en", "gu", "hi"] as const;
export type Locale = (typeof LOCALES)[number];
export const LOCALE_STORAGE_KEY = "crm.locale";

export const catalogs: Record<Locale, Messages> = { en, gu, hi };

/** BCP-47 tags used for Intl formatting (dates, numbers, currency). */
export const intlLocale: Record<Locale, string> = { en: "en-IN", gu: "gu-IN", hi: "hi-IN" };

export function translate(locale: Locale, key: MessageKey, vars?: Record<string, string | number>): string {
  const template = catalogs[locale][key] ?? en[key];
  if (!vars) return template;
  return template.replace(/\{(\w+)\}/g, (m, name: string) => (name in vars ? String(vars[name]) : m));
}

type I18nValue = {
  locale: Locale;
  setLocale: (l: Locale) => void;
  t: (key: MessageKey, vars?: Record<string, string | number>) => string;
  formatDateTime: (d: Date) => string;
  /** Date only, medium style ("17 Dec 2026"). */
  formatDate: (d: Date) => string;
  /** "3 minutes ago", localised. */
  formatRelative: (d: Date) => string;
};

export function relativeTime(locale: Locale, d: Date, now: Date = new Date()): string {
  const rtf = new Intl.RelativeTimeFormat(intlLocale[locale], { numeric: "auto" });
  const secs = Math.round((d.getTime() - now.getTime()) / 1000);
  const abs = Math.abs(secs);
  if (abs < 45) return rtf.format(0, "second");
  if (abs < 3600) return rtf.format(Math.round(secs / 60), "minute");
  if (abs < 86400) return rtf.format(Math.round(secs / 3600), "hour");
  if (abs < 86400 * 30) return rtf.format(Math.round(secs / 86400), "day");
  return new Intl.DateTimeFormat(intlLocale[locale], { dateStyle: "medium" }).format(d);
}

const I18nContext = createContext<I18nValue | null>(null);

export function I18nProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState<Locale>("en");

  useEffect(() => {
    const stored = localStorage.getItem(LOCALE_STORAGE_KEY);
    if (stored && (LOCALES as readonly string[]).includes(stored)) setLocaleState(stored as Locale);
  }, []);

  useEffect(() => {
    document.documentElement.lang = locale;
  }, [locale]);

  const setLocale = useCallback((l: Locale) => {
    localStorage.setItem(LOCALE_STORAGE_KEY, l);
    setLocaleState(l);
  }, []);

  const value = useMemo<I18nValue>(
    () => ({
      locale,
      setLocale,
      t: (key, vars) => translate(locale, key, vars),
      formatDateTime: (d) =>
        new Intl.DateTimeFormat(intlLocale[locale], { dateStyle: "medium", timeStyle: "medium" }).format(d),
      formatDate: (d) => new Intl.DateTimeFormat(intlLocale[locale], { dateStyle: "medium" }).format(d),
      formatRelative: (d) => relativeTime(locale, d),
    }),
    [locale, setLocale],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nValue {
  const ctx = useContext(I18nContext);
  if (!ctx) throw new Error("useI18n must be used inside <I18nProvider>");
  return ctx;
}

export type { MessageKey };
