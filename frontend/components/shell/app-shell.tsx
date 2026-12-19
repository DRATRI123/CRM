"use client";

import { useCallback, useEffect, useState, type ReactNode } from "react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { Menu, Moon, PanelLeft, Search, Sun, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { cn } from "@/lib/cn";
import { LOCALES, useI18n, type Locale } from "@/lib/i18n";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { activeHref, visibleNavigation } from "@/lib/navigation";
import { useTheme } from "@/lib/theme";

import { CommandPalette } from "./command-palette";
import { CompanySwitcher } from "./company-switcher";
import { OfflineBanner } from "./offline-banner";
import { UserMenu } from "./user-menu";
import { NotificationBell } from "@/components/notifications/bell";

const SIDEBAR_KEY = "crm.sidebar.collapsed";

function Logo({ compact }: { compact: boolean }) {
  const { t } = useI18n();
  return (
    <div className="flex items-center gap-2.5">
      <div className="grid size-7 shrink-0 place-items-center rounded-md bg-ink text-canvas">
        {/* Monogram: two ledger rules and a saffron mark. */}
        <svg viewBox="0 0 16 16" className="size-4" aria-hidden>
          <rect x="3" y="4" width="10" height="1.6" rx=".8" fill="currentColor" />
          <rect x="3" y="7.2" width="7" height="1.6" rx=".8" fill="currentColor" />
          <rect x="3" y="10.4" width="4" height="1.6" rx=".8" fill="var(--saffron)" />
        </svg>
      </div>
      {!compact && (
        <div className="leading-tight">
          <div className="text-[14px] font-semibold tracking-[-0.01em]">{t("app.name")}</div>
          <div className="text-[11px] text-ink-subtle">{t("app.tagline")}</div>
        </div>
      )}
    </div>
  );
}

function SidebarNav({ compact, onNavigate }: { compact: boolean; onNavigate?: () => void }) {
  const pathname = usePathname();
  const { t } = useI18n();
  const { can } = useCompany();
  const { me } = useAuth();
  return (
    <nav className="flex flex-col gap-5">
      {visibleNavigation(can, !!me?.user.is_platform_admin).map((section) => (
        <div key={section.label}>
          {!compact && (
            <div className="mb-1.5 px-2.5 text-[11px] font-medium tracking-wider text-ink-subtle uppercase">
              {t(section.label)}
            </div>
          )}
          <ul className="flex flex-col gap-0.5">
            {section.items.map((item) => {
              const active = activeHref(pathname) === item.href;
              const Icon = item.icon;
              return (
                <li key={item.href}>
                  <Link
                    href={item.href}
                    onClick={onNavigate}
                    title={compact ? t(item.label) : undefined}
                    aria-current={active ? "page" : undefined}
                    className={cn(
                      "group relative flex h-8 items-center gap-2.5 rounded-md px-2.5 text-[13.5px] transition-colors",
                      compact && "justify-center px-0",
                      active ? "bg-surface-raised text-ink shadow-card" : "text-ink-muted hover:bg-surface-sunken hover:text-ink",
                    )}
                  >
                    {active && <span className="absolute top-1.5 bottom-1.5 left-0 w-0.5 rounded-full bg-accent" />}
                    <Icon className={cn("size-4 shrink-0", active ? "text-accent" : "text-ink-subtle group-hover:text-ink-muted")} />
                    {!compact && <span className="truncate">{t(item.label)}</span>}
                  </Link>
                </li>
              );
            })}
          </ul>
        </div>
      ))}
    </nav>
  );
}

export function AppShell({ children }: { children: ReactNode }) {
  const { t, locale, setLocale } = useI18n();
  const { resolved, toggle } = useTheme();
  const [collapsed, setCollapsed] = useState(false);
  const [mobileOpen, setMobileOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);

  useEffect(() => setCollapsed(localStorage.getItem(SIDEBAR_KEY) === "1"), []);

  const toggleCollapsed = useCallback(() => {
    setCollapsed((c) => {
      localStorage.setItem(SIDEBAR_KEY, c ? "0" : "1");
      return !c;
    });
  }, []);

  // Global shortcuts: ⌘K / Ctrl+K palette, ⌘\ / Ctrl+\ sidebar.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((o) => !o);
      } else if (mod && e.key === "\\") {
        e.preventDefault();
        toggleCollapsed();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [toggleCollapsed]);

  return (
    <div className="flex min-h-dvh">
      {/* Desktop sidebar */}
      <aside
        className={cn(
          "sticky top-0 hidden h-dvh shrink-0 flex-col border-r border-border bg-canvas px-3 py-4 transition-[width] duration-200 ease-out-soft md:flex print:hidden",
          collapsed ? "w-[60px]" : "w-[248px]",
        )}
      >
        <div className={cn("mb-4 px-1", collapsed && "flex justify-center px-0")}>
          <Logo compact={collapsed} />
        </div>
        <div className="mb-5">
          <CompanySwitcher compact={collapsed} />
        </div>
        <div className="-mx-1 min-h-0 flex-1 overflow-y-auto px-1">
          <SidebarNav compact={collapsed} />
        </div>
        <div className="flex justify-end pt-2">
          <Button variant="ghost" size="icon" onClick={toggleCollapsed} aria-label={t("shell.toggleSidebar")} title="⌘\">
            <PanelLeft className="size-4" />
          </Button>
        </div>
      </aside>

      {/* Mobile drawer */}
      {mobileOpen && (
        <div className="fixed inset-0 z-40 md:hidden">
          <div className="absolute inset-0 bg-ink/30" onClick={() => setMobileOpen(false)} aria-hidden />
          <aside className="animate-pop-in absolute inset-y-0 left-0 flex w-[280px] flex-col bg-canvas px-3 py-4 shadow-pop">
            <div className="mb-4 flex items-center justify-between px-1">
              <Logo compact={false} />
              <Button variant="ghost" size="icon" onClick={() => setMobileOpen(false)} aria-label={t("shell.closeMenu")}>
                <X className="size-4" />
              </Button>
            </div>
            <div className="mb-5">
              <CompanySwitcher compact={false} onNavigate={() => setMobileOpen(false)} />
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto">
              <SidebarNav compact={false} onNavigate={() => setMobileOpen(false)} />
            </div>
          </aside>
        </div>
      )}

      <div className="flex min-w-0 flex-1 flex-col overflow-x-clip">
        <header className="sticky top-0 z-30 flex h-14 items-center gap-3 border-b border-border bg-canvas/85 px-4 backdrop-blur-md md:px-6 print:hidden">
          <Button variant="ghost" size="icon" className="md:hidden" onClick={() => setMobileOpen(true)} aria-label={t("shell.openMenu")}>
            <Menu className="size-4" />
          </Button>
          <button
            type="button"
            onClick={() => setPaletteOpen(true)}
            className="flex h-9 min-w-0 flex-1 items-center gap-2.5 md:max-w-md rounded-md border border-border bg-surface px-3 text-left text-sm text-ink-subtle transition-colors hover:border-border-strong"
          >
            <Search className="size-4" aria-hidden />
            <span className="flex-1 truncate">{t("shell.search")}</span>
            <span className="hidden items-center gap-1 sm:flex">
              <Kbd>⌘</Kbd>
              <Kbd>K</Kbd>
            </span>
          </button>
          <div className="ml-auto flex shrink-0 items-center gap-1">
            <label className="sr-only" htmlFor="locale-select">
              {t("shell.language")}
            </label>
            <select
              id="locale-select"
              value={locale}
              onChange={(e) => setLocale(e.target.value as Locale)}
              className="h-9 max-w-[92px] cursor-pointer rounded-md bg-transparent px-1 sm:max-w-none sm:px-2 text-[13px] text-ink-muted outline-none hover:bg-surface-sunken hover:text-ink"
            >
              {LOCALES.map((l) => (
                <option key={l} value={l}>
                  {t(`lang.${l}`)}
                </option>
              ))}
            </select>
            <Button
              variant="ghost"
              size="icon"
              onClick={toggle}
              aria-label={t(resolved === "dark" ? "shell.theme.light" : "shell.theme.dark")}
            >
              {resolved === "dark" ? <Sun className="size-4" /> : <Moon className="size-4" />}
            </Button>
            <NotificationBell />
            <UserMenu />
          </div>
        </header>
        <OfflineBanner />
        <main className="mx-auto w-full max-w-6xl flex-1 px-4 py-6 md:px-8 md:py-10 print:max-w-none print:p-0">{children}</main>
      </div>

      <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} />
    </div>
  );
}
