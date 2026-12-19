"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { useRouter } from "next/navigation";
import { CornerDownLeft, Search } from "lucide-react";

import { Kbd } from "@/components/ui/kbd";
import { cn } from "@/lib/cn";
import { filterCommands, type Command } from "@/lib/commands";
import { LOCALES, useI18n } from "@/lib/i18n";
import { useAuth } from "@/lib/auth";
import { useCompany } from "@/lib/company";
import { visibleNavigation } from "@/lib/navigation";
import { useTheme } from "@/lib/theme";

export function CommandPalette({ open, onClose }: { open: boolean; onClose: () => void }) {
  const router = useRouter();
  const { t, setLocale } = useI18n();
  const { toggle, resolved } = useTheme();
  const { can, companies, active: activeCompany, switchTo } = useCompany();
  const { me } = useAuth();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const commands = useMemo<Command[]>(() => {
    const nav: Command[] = visibleNavigation(can, !!me?.user.is_platform_admin).flatMap((s) =>
      s.items.map((i) => ({
        id: `nav:${i.href}`,
        group: "navigate" as const,
        label: t(i.label),
        keywords: i.keywords,
        run: () => router.push(i.href),
      })),
    );
    const prefs: Command[] = [
      {
        id: "theme:toggle",
        group: "preferences",
        label: t(resolved === "dark" ? "shell.theme.light" : "shell.theme.dark"),
        keywords: ["theme", "dark", "light", "appearance"],
        run: toggle,
      },
      ...LOCALES.map((l) => ({
        id: `locale:${l}`,
        group: "preferences" as const,
        label: `${t("shell.language")}: ${t(`lang.${l}`)}`,
        keywords: ["language", "locale", l],
        run: () => setLocale(l),
      })),
    ];
    const switchers: Command[] = companies
      .filter((c) => c.company_id !== activeCompany?.company_id)
      .map((c) => ({
        id: `company:${c.company_id}`,
        group: "companies" as const,
        label: t("palette.switchTo", { name: c.company_name }),
        keywords: ["company", "switch", c.company_slug],
        run: () => switchTo(c.company_id),
      }));
    return [...nav, ...switchers, ...prefs];
  }, [t, router, toggle, resolved, setLocale, can, me, companies, activeCompany, switchTo]);

  const results = useMemo(() => filterCommands(commands, query), [commands, query]);

  useEffect(() => {
    if (open) {
      setQuery("");
      setActive(0);
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [open]);

  useEffect(() => setActive(0), [query]);

  if (!open) return null;

  const run = (c: Command | undefined) => {
    if (!c) return;
    onClose();
    c.run();
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActive((i) => Math.min(i + 1, results.length - 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive((i) => Math.max(i - 1, 0));
    } else if (e.key === "Enter") {
      e.preventDefault();
      run(results[active]);
    } else if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  };

  let lastGroup: string | null = null;

  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center px-4 pt-[12vh]" role="presentation">
      <div className="absolute inset-0 bg-ink/25 backdrop-blur-[2px]" onClick={onClose} aria-hidden />
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t("palette.placeholder")}
        className="animate-pop-in relative w-full max-w-xl overflow-hidden rounded-xl border border-border bg-surface-raised shadow-pop"
        onKeyDown={onKeyDown}
      >
        <div className="flex items-center gap-3 border-b border-border px-4">
          <Search className="size-4 text-ink-subtle" aria-hidden />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder={t("palette.placeholder")}
            className="h-12 flex-1 bg-transparent text-[15px] text-ink outline-none placeholder:text-ink-subtle"
            role="combobox"
            aria-expanded="true"
            aria-controls="palette-results"
            aria-activedescendant={results[active] ? `cmd-${results[active].id}` : undefined}
          />
          <Kbd>Esc</Kbd>
        </div>
        <ul id="palette-results" role="listbox" className="max-h-80 overflow-y-auto p-2">
          {results.length === 0 && <li className="px-3 py-8 text-center text-sm text-ink-muted">{t("palette.empty")}</li>}
          {results.map((c, i) => {
            const header = c.group !== lastGroup;
            lastGroup = c.group;
            return (
              <li key={c.id} role="presentation">
                {header && (
                  <div className="px-3 pt-2 pb-1 text-[11px] font-medium tracking-wider text-ink-subtle uppercase">
                    {t(`palette.group.${c.group}`)}
                  </div>
                )}
                <div
                  id={`cmd-${c.id}`}
                  role="option"
                  aria-selected={i === active}
                  onMouseMove={() => setActive(i)}
                  onClick={() => run(c)}
                  className={cn(
                    "flex cursor-pointer items-center justify-between rounded-md px-3 py-2 text-sm",
                    i === active ? "bg-accent-soft text-ink" : "text-ink-muted",
                  )}
                >
                  {c.label}
                  {i === active && <CornerDownLeft className="size-3.5 text-accent" aria-hidden />}
                </div>
              </li>
            );
          })}
        </ul>
        <div className="border-t border-border px-4 py-2 text-[11px] text-ink-subtle">{t("palette.hint")}</div>
      </div>
    </div>
  );
}
