export type Command = {
  id: string;
  group: "navigate" | "companies" | "preferences";
  label: string;
  keywords: string[];
  run: () => void;
};

/**
 * Rank commands for a query. Every whitespace-separated token must appear in
 * the label or keywords; label prefix matches rank first.
 */
export function filterCommands(commands: Command[], query: string): Command[] {
  const tokens = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return commands;
  const scored: { c: Command; score: number }[] = [];
  for (const c of commands) {
    const label = c.label.toLowerCase();
    const hay = [label, ...c.keywords.map((k) => k.toLowerCase())].join(" ");
    if (!tokens.every((t) => hay.includes(t))) continue;
    const first = tokens[0]!;
    const score = label.startsWith(first) ? 0 : label.includes(first) ? 1 : 2;
    scored.push({ c, score });
  }
  return scored.sort((a, b) => a.score - b.score).map((s) => s.c);
}
