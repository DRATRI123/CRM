"use client";

import { useEffect, useId, useState } from "react";
import { Search, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { RecordPage } from "@/lib/api";
import { cn } from "@/lib/cn";
import { useCompany } from "@/lib/company";
import { query } from "@/lib/crm";
import { useI18n } from "@/lib/i18n";

export type PickedRecord = { id: string; label: string; sub?: string };

/** Search-as-you-type chooser of a module's records (only ones the user may see). */
export function RecordPicker({
  id,
  moduleId,
  value,
  onChange,
  invalid,
  disabled,
  exclude,
}: {
  id: string;
  moduleId: string;
  value: PickedRecord | null;
  onChange: (r: PickedRecord | null) => void;
  invalid?: boolean;
  disabled?: boolean;
  exclude?: string;
}) {
  const { t } = useI18n();
  const { api } = useCompany();
  const listId = useId();
  const [q, setQ] = useState("");
  const [results, setResults] = useState<PickedRecord[]>([]);
  const [open, setOpen] = useState(false);
  const [cursor, setCursor] = useState(0);

  useEffect(() => {
    if (!open) return;
    let live = true;
    const h = setTimeout(() => {
      api<RecordPage>(`/api/v1/custom/modules/${moduleId}/records${query({ q: q.trim(), per_page: 8, sort: q.trim() ? "title" : "number", dir: q.trim() ? "asc" : "desc" })}`)
        .then((r) => {
          if (!live) return;
          setResults(r.data.filter((x) => x.id !== exclude).map((x) => ({ id: x.id, label: x.title, sub: x.key })));
          setCursor(0);
        })
        .catch(() => live && setResults([]));
    }, 200);
    return () => {
      live = false;
      clearTimeout(h);
    };
  }, [api, q, open, moduleId, exclude]);

  if (value) {
    return (
      <div className="flex h-9 items-center justify-between gap-2 rounded-md border border-border bg-surface-raised px-3 text-[13.5px]">
        <span className="min-w-0 truncate">
          <span className="font-medium">{value.label}</span>
          {value.sub && <span className="ml-2 font-mono text-[11.5px] text-ink-subtle">{value.sub}</span>}
        </span>
        {!disabled && (
          <Button variant="ghost" size="sm" className="-mr-2 h-7 px-1.5" onClick={() => onChange(null)} aria-label={t("custom.record.clearLink")}>
            <X className="size-3.5" aria-hidden />
          </Button>
        )}
      </div>
    );
  }
  const pick = (r: PickedRecord) => {
    onChange(r);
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
        placeholder={t("custom.record.searchLink")}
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
            <li className="px-3 py-2 text-[13px] text-ink-subtle">{t("custom.record.noLinkMatch")}</li>
          ) : (
            results.map((r, i) => (
              <li
                key={r.id}
                role="option"
                aria-selected={i === cursor}
                onMouseDown={(e) => {
                  e.preventDefault();
                  pick(r);
                }}
                onMouseEnter={() => setCursor(i)}
                className={cn("flex cursor-pointer items-center gap-2 px-3 py-2 text-[13.5px]", i === cursor && "bg-surface-sunken")}
              >
                <span className="truncate">{r.label}</span>
                <span className="ml-auto shrink-0 font-mono text-[11.5px] text-ink-subtle">{r.sub}</span>
              </li>
            ))
          )}
        </ul>
      )}
    </div>
  );
}
