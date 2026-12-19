"use client";

import { useState } from "react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { BookOpen, Info } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { helpFor, type HelpTopic } from "@/lib/help";
import { useI18n } from "@/lib/i18n";

/**
 * The "i" next to a page title: what this section is for, how to use it and
 * examples. Renders nothing on pages without help.
 */
export function HelpButton({ className }: { className?: string }) {
  const { t } = useI18n();
  const pathname = usePathname() ?? "/";
  const [open, setOpen] = useState(false);
  const topic = helpFor(pathname);
  if (!topic) return null;
  return (
    <>
      <Button
        variant="ghost"
        size="icon"
        className={className}
        onClick={() => setOpen(true)}
        aria-label={t("help.about", { name: topic.title })}
        title={t("help.about", { name: topic.title })}
      >
        <Info className="size-4" aria-hidden />
      </Button>
      <Dialog open={open} onClose={() => setOpen(false)} title={topic.title} description={topic.purpose} side>
        <HelpBody topic={topic} />
        <div className="mt-6 border-t border-border pt-4">
          <Link href={`/help#${anchor(topic.href)}`} onClick={() => setOpen(false)} className="inline-flex items-center gap-1.5 text-[13px] font-medium text-accent hover:underline">
            <BookOpen className="size-3.5" aria-hidden />
            {t("help.fullGuide")}
          </Link>
        </div>
      </Dialog>
    </>
  );
}

export function HelpBody({ topic }: { topic: HelpTopic }) {
  const { t } = useI18n();
  return (
    <div className="flex flex-col gap-5 text-[13.5px] leading-relaxed">
      <section>
        <h3 className="mb-2 text-[12px] font-semibold uppercase tracking-[0.06em] text-ink-subtle">{t("help.steps")}</h3>
        <ol className="flex list-decimal flex-col gap-1.5 pl-5 marker:text-ink-subtle">
          {topic.steps.map((s) => (
            <li key={s}>{s}</li>
          ))}
        </ol>
      </section>
      <section>
        <h3 className="mb-2 text-[12px] font-semibold uppercase tracking-[0.06em] text-ink-subtle">{t("help.useCases")}</h3>
        <ul className="flex list-disc flex-col gap-1.5 pl-5 marker:text-ink-subtle">
          {topic.useCases.map((s) => (
            <li key={s}>{s}</li>
          ))}
        </ul>
      </section>
      {topic.tips && topic.tips.length > 0 && (
        <section className="rounded-lg bg-accent-soft/60 px-3.5 py-3">
          <h3 className="mb-1 text-[12px] font-semibold uppercase tracking-[0.06em] text-accent">{t("help.tips")}</h3>
          {topic.tips.map((s) => (
            <p key={s}>{s}</p>
          ))}
        </section>
      )}
    </div>
  );
}

/** `#crm-leads` for `/crm/leads`, `#overview` for `/`. */
export function anchor(href: string): string {
  return href === "/" ? "overview" : href.slice(1).replace(/\//g, "-");
}
