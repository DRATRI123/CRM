import { cn } from "@/lib/cn";

/** Segmented control used as a tab list. */
export function Tabs<K extends string>({
  value,
  onChange,
  items,
  label,
  className,
}: {
  value: K;
  onChange: (k: K) => void;
  items: { key: K; label: string; count?: number }[];
  label: string;
  className?: string;
}) {
  return (
    <div role="tablist" aria-label={label} className={cn("inline-flex max-w-full overflow-x-auto rounded-md border border-border bg-surface-sunken p-0.5", className)}>
      {items.map((i) => (
        <button
          key={i.key}
          type="button"
          role="tab"
          aria-selected={value === i.key}
          onClick={() => onChange(i.key)}
          className={cn(
            "flex h-8 shrink-0 items-center gap-1.5 rounded-[5px] px-3 text-[13px] whitespace-nowrap transition-colors",
            value === i.key ? "bg-surface-raised font-medium text-ink shadow-card" : "text-ink-muted hover:text-ink",
          )}
        >
          {i.label}
          {i.count !== undefined && i.count > 0 && (
            <span className="rounded-full bg-accent px-1.5 font-mono text-[10.5px] leading-4 text-accent-ink tabular-nums">{i.count}</span>
          )}
        </button>
      ))}
    </div>
  );
}
