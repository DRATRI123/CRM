"use client";

import Link from "next/link";

import { HelpBody, anchor } from "@/components/help/help-button";
import { Card } from "@/components/ui/card";
import { HELP_INTRO, helpGroups } from "@/lib/help";
import { useI18n } from "@/lib/i18n";

export default function HelpPage() {
  const { t, locale } = useI18n();
  const groups = helpGroups();
  return (
    <div className="flex flex-col gap-8">
      <header>
        <h1 className="text-[26px] font-semibold tracking-[-0.02em]">{t("help.title")}</h1>
        <p className="mt-1 max-w-2xl text-sm text-ink-muted">{t("help.subtitle")}</p>
        {locale !== "en" && <p className="mt-1 text-[12.5px] text-ink-subtle">{t("help.languageNote")}</p>}
      </header>

      <Card className="p-6">
        <h2 className="text-[17px] font-semibold">{HELP_INTRO.title}</h2>
        <div className="mt-2 flex max-w-3xl flex-col gap-2 text-[13.5px] leading-relaxed text-ink-muted">
          {HELP_INTRO.body.map((p) => (
            <p key={p}>{p}</p>
          ))}
        </div>
        <h3 className="mt-5 text-[12px] font-semibold uppercase tracking-[0.06em] text-ink-subtle">{t("help.start")}</h3>
        <ol className="mt-2 flex max-w-3xl list-decimal flex-col gap-1.5 pl-5 text-[13.5px] leading-relaxed marker:text-ink-subtle">
          {HELP_INTRO.start.map((s) => (
            <li key={s}>{s}</li>
          ))}
        </ol>
      </Card>

      <nav aria-label={t("help.contents")} className="grid gap-x-6 gap-y-4 sm:grid-cols-2 lg:grid-cols-3">
        {groups.map((g) => (
          <div key={g.title}>
            <h2 className="mb-1.5 text-[12px] font-semibold uppercase tracking-[0.06em] text-ink-subtle">{g.title}</h2>
            <ul className="flex flex-col gap-1 text-[13.5px]">
              {g.topics.map((topic) => (
                <li key={topic.href}>
                  <a href={`#${anchor(topic.href)}`} className="text-accent hover:underline">
                    {topic.title}
                  </a>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </nav>

      {groups.map((g) => (
        <section key={g.title} className="flex flex-col gap-4">
          <h2 className="text-[19px] font-semibold tracking-[-0.01em]">{g.title}</h2>
          {g.topics.map((topic) => (
            <Card key={topic.href} id={anchor(topic.href)} className="scroll-mt-20 p-6">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <h3 className="text-[16px] font-semibold">{topic.title}</h3>
                <Link href={topic.href} className="text-[12.5px] text-accent hover:underline">
                  {topic.href}
                </Link>
              </div>
              <p className="mb-4 mt-1 max-w-3xl text-[13.5px] text-ink-muted">{topic.purpose}</p>
              <HelpBody topic={topic} />
            </Card>
          ))}
        </section>
      ))}
    </div>
  );
}
