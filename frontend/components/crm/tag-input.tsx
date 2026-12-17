"use client";

import { useId, useState, type KeyboardEvent } from "react";
import { X } from "lucide-react";

import { parseTags } from "@/lib/crm";
import { useI18n } from "@/lib/i18n";

/** Tags as removable chips; Enter, comma or leaving the box adds what was typed. */
export function TagInput({
  value,
  onChange,
  suggestions = [],
  id,
  placeholder,
}: {
  value: string[];
  onChange: (tags: string[]) => void;
  suggestions?: string[];
  id?: string;
  placeholder?: string;
}) {
  const { t } = useI18n();
  const [draft, setDraft] = useState("");
  const listId = useId();
  const commit = () => {
    if (draft.trim()) onChange(parseTags(draft, value));
    setDraft("");
  };
  const onKey = (e: KeyboardEvent<HTMLInputElement>) => {
    if (e.key === "Enter" || e.key === ",") {
      e.preventDefault();
      commit();
    } else if (e.key === "Backspace" && !draft && value.length) {
      onChange(value.slice(0, -1));
    }
  };
  const lower = new Set(value.map((v) => v.toLowerCase()));
  return (
    <div className="flex min-h-9 flex-wrap items-center gap-1.5 rounded-md border border-border bg-surface-raised px-2 py-1 focus-within:border-accent focus-within:ring-2 focus-within:ring-accent/20">
      {value.map((tag) => (
        <span key={tag} className="inline-flex h-6 items-center gap-1 rounded-sm bg-accent-soft pr-0.5 pl-2 text-[12px] font-medium text-accent">
          {tag}
          <button
            type="button"
            onClick={() => onChange(value.filter((x) => x !== tag))}
            className="grid size-5 place-items-center rounded-sm hover:bg-accent/15"
            aria-label={t("crm.tags.remove", { tag })}
          >
            <X className="size-3" />
          </button>
        </span>
      ))}
      <input
        id={id}
        value={draft}
        list={listId}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={onKey}
        onBlur={commit}
        placeholder={value.length ? undefined : (placeholder ?? t("crm.tags.placeholder"))}
        className="h-7 min-w-24 flex-1 bg-transparent text-[13.5px] outline-none placeholder:text-ink-subtle"
      />
      <datalist id={listId}>
        {suggestions.filter((s) => !lower.has(s.toLowerCase())).slice(0, 50).map((s) => (
          <option key={s} value={s} />
        ))}
      </datalist>
    </div>
  );
}
