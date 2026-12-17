"use client";

import { useEffect, useId, useState } from "react";
import { Building2, Search, User, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { Customer, Paged } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { useI18n } from "@/lib/i18n";

export type PickedCustomer = { id: string; name: string };

/** Search-as-you-type customer chooser (only customers the user may see are offered). */
export function CustomerPicker({
  id,
  value,
  onChange,
  invalid,
  disabled,
}: {
  id: string;
  value: PickedCustomer | null;
  onChange: (c: PickedCustomer | null) => void;
  invalid?: boolean;
  disabled?: boolean;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const listId = useId();
  const [q, setQ] = useState("");
  const [results, setResults] = useState<Customer[]>([]);
  const [open, setOpen] = useState(false);
  const [cursor, setCursor] = useState(0);

  useEffect(() => {
    if (!open) return;
    let live = true;
    const h = setTimeout(() => {
      api<Paged<Customer>>(`/api/v1/customers${query({ q: q.trim(), per_page: 8, sort: q.trim() ? "name" : "activity" })}`)
        .then((r) => live && (setResults(r.data), setCursor(0)))
        .catch(() => live && setResults([]));
    }, 200);
    return () => {
      live = false;
      clearTimeout(h);
    };
  }, [api, q, open]);

  if (value) {
    return (
      <div className="flex h-9 items-center justify-between gap-2 rounded-md border border-border bg-surface-raised px-3 text-[13.5px]">
        <span className="truncate font-medium">{value.name}</span>
        {!disabled && (
          <Button variant="ghost" size="sm" className="-mr-2 h-7 px-1.5" onClick={() => onChange(null)} aria-label={t("sales.customer.change")}>
            <X className="size-3.5" aria-hidden />
          </Button>
        )}
      </div>
    );
  }

  const pick = (c: Customer) => {
    onChange({ id: c.id, name: c.display_name });
    setOpen(false);
    setQ("");
  };

  return (
    <div className="relative">
      <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-ink-subtle" aria-hidden />
      <Input
        id={id}
        role="combobox"
        aria-expanded={open}
        aria-controls={listId}
        aria-autocomplete="list"
        autoComplete="off"
        invalid={invalid}
        disabled={disabled}
        value={q}
        placeholder={t("sales.customer.search")}
        className="pl-9"
        onChange={(e) => {
          setQ(e.target.value);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onBlur={() => setTimeout(() => setOpen(false), 150)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            setCursor((c) => Math.min(c + 1, results.length - 1));
          } else if (e.key === "ArrowUp") {
            e.preventDefault();
            setCursor((c) => Math.max(c - 1, 0));
          } else if (e.key === "Enter" && open && results[cursor]) {
            e.preventDefault();
            pick(results[cursor]);
          } else if (e.key === "Escape") setOpen(false);
        }}
      />
      {open && (
        <ul id={listId} role="listbox" className="absolute z-20 mt-1 max-h-64 w-full overflow-y-auto rounded-md border border-border bg-surface-raised py-1 shadow-pop">
          {results.length === 0 ? (
            <li className="px-3 py-2 text-[13px] text-ink-subtle">{t("sales.customer.none")}</li>
          ) : (
            results.map((c, i) => {
              const Icon = c.kind === "business" ? Building2 : User;
              return (
                <li
                  key={c.id}
                  role="option"
                  aria-selected={i === cursor}
                  onMouseDown={(e) => {
                    e.preventDefault();
                    pick(c);
                  }}
                  onMouseEnter={() => setCursor(i)}
                  className={cn("flex cursor-pointer items-center gap-2 px-3 py-2 text-[13.5px]", i === cursor && "bg-surface-sunken")}
                >
                  <Icon className="size-3.5 shrink-0 text-ink-subtle" aria-hidden />
                  <span className="truncate">{c.display_name}</span>
                  {c.email && <span className="ml-auto truncate text-[12px] text-ink-subtle">{c.email}</span>}
                </li>
              );
            })
          )}
        </ul>
      )}
    </div>
  );
}
