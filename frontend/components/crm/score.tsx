"use client";

import { cn } from "@/lib/cn";
import { scoreBand } from "@/lib/crm";
import { useI18n } from "@/lib/i18n";

const COLORS = { cold: "var(--ink-subtle)", warm: "var(--saffron)", hot: "var(--accent)" } as const;

/** Lead score as a small ring with the number inside. */
export function ScoreRing({ score, size = "sm" }: { score: number; size?: "sm" | "lg" }) {
  const { t } = useI18n();
  const band = scoreBand(score);
  const r = size === "lg" ? 22 : 13;
  const stroke = size === "lg" ? 4 : 3;
  const box = (r + stroke) * 2;
  const c = 2 * Math.PI * r;
  return (
    <span
      className="relative inline-grid shrink-0 place-items-center"
      style={{ width: box, height: box }}
      title={t(`crm.score.${band}`)}
      role="img"
      aria-label={t("crm.score.label", { score, band: t(`crm.score.${band}`) })}
    >
      <svg width={box} height={box} className="-rotate-90" aria-hidden>
        <circle cx={box / 2} cy={box / 2} r={r} fill="none" stroke="var(--border)" strokeWidth={stroke} />
        <circle
          cx={box / 2}
          cy={box / 2}
          r={r}
          fill="none"
          stroke={COLORS[band]}
          strokeWidth={stroke}
          strokeLinecap="round"
          strokeDasharray={`${(score / 100) * c} ${c}`}
        />
      </svg>
      <span className={cn("absolute font-mono font-medium tabular-nums", size === "lg" ? "text-[15px]" : "text-[10.5px]")}>{score}</span>
    </span>
  );
}
