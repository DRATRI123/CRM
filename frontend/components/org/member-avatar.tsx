import { cn } from "@/lib/cn";
import { monogram } from "@/lib/company";

/** Deterministic, calm colour per person so lists are scannable. */
const PALETTE = ["#0F6E5F", "#D9731A", "#3F5BA9", "#8A4FA3", "#2F7D32", "#A8493B", "#2D7F94", "#6B6B2F"];

export function hueFor(seed: string): string {
  let h = 0;
  for (const ch of seed) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return PALETTE[h % PALETTE.length]!;
}

export function MemberAvatar({ name, seed, size = "md", dim }: { name: string; seed: string; size?: "sm" | "md" | "lg"; dim?: boolean }) {
  return (
    <span
      aria-hidden
      className={cn(
        "grid shrink-0 place-items-center rounded-full font-semibold text-white",
        size === "sm" && "size-6 text-[10px]",
        size === "md" && "size-9 text-[12px]",
        size === "lg" && "size-12 text-[15px]",
        dim && "opacity-50 grayscale",
      )}
      style={{ background: hueFor(seed) }}
    >
      {monogram(name)}
    </span>
  );
}
