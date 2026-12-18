import { Fragment, useMemo, type ReactNode } from "react";

import { parseMarkdown, type Block, type Inline } from "@/lib/assistant";
import { cn } from "@/lib/cn";

function inline(nodes: Inline[]): ReactNode {
  return nodes.map((n, i) => {
    switch (n.t) {
      case "text":
        return <Fragment key={i}>{n.v}</Fragment>;
      case "strong":
        return (
          <strong key={i} className="font-semibold text-ink">
            {inline(n.c)}
          </strong>
        );
      case "em":
        return <em key={i}>{inline(n.c)}</em>;
      case "code":
        return (
          <code key={i} className="rounded bg-surface-sunken px-1 py-0.5 font-mono text-[0.9em]">
            {n.v}
          </code>
        );
    }
  });
}

function block(b: Block, i: number): ReactNode {
  switch (b.t) {
    case "h": {
      const cls = b.level === 1 ? "text-[17px]" : b.level === 2 ? "text-[15.5px]" : "text-[14.5px]";
      const Tag = (`h${b.level + 2}` as "h3" | "h4" | "h5");
      return (
        <Tag key={i} className={cn("mt-4 mb-1.5 font-semibold tracking-tight text-ink first:mt-0", cls)}>
          {inline(b.c)}
        </Tag>
      );
    }
    case "p":
      return (
        <p key={i} className="my-2 first:mt-0 last:mb-0">
          {inline(b.c)}
        </p>
      );
    case "ul":
      return (
        <ul key={i} className="my-2 list-disc space-y-1 ps-5 marker:text-ink-subtle">
          {b.items.map((it, k) => (
            <li key={k}>{inline(it)}</li>
          ))}
        </ul>
      );
    case "ol":
      return (
        <ol key={i} start={b.start} className="my-2 list-decimal space-y-1 ps-5 marker:text-ink-subtle">
          {b.items.map((it, k) => (
            <li key={k}>{inline(it)}</li>
          ))}
        </ol>
      );
    case "table":
      return (
        <div key={i} className="my-3 overflow-x-auto rounded-lg border border-border">
          <table className="w-full border-collapse text-[13px]">
            <thead className="bg-surface-sunken text-ink-muted">
              <tr>
                {b.head.map((h, k) => (
                  <th key={k} scope="col" className={cn("px-3 py-2 font-medium", alignClass(b.align[k]))}>
                    {inline(h)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {b.rows.map((r, k) => (
                <tr key={k} className="border-t border-border">
                  {r.map((c, j) => (
                    <td key={j} className={cn("px-3 py-2 tabular-nums", alignClass(b.align[j]))}>
                      {inline(c)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
    case "code":
      return (
        <pre key={i} className="my-3 overflow-x-auto rounded-lg bg-surface-sunken p-3 font-mono text-[12.5px] leading-relaxed">
          {b.v}
        </pre>
      );
    case "quote":
      return (
        <blockquote key={i} className="my-2 border-s-2 border-border-strong ps-3 text-ink-muted">
          {inline(b.c)}
        </blockquote>
      );
    case "hr":
      return <hr key={i} className="my-4 border-border" />;
  }
}

const alignClass = (a: "left" | "right" | "center" | undefined) => (a === "right" ? "text-end" : a === "center" ? "text-center" : "text-start");

/** Renders an answer's Markdown as plain React elements (no HTML injection). */
export function Markdown({ source, className }: { source: string; className?: string }) {
  const blocks = useMemo(() => parseMarkdown(source), [source]);
  return <div className={cn("text-[14px] leading-relaxed text-ink", className)}>{blocks.map(block)}</div>;
}
