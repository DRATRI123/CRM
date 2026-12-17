import { Activity, Palette, ShieldCheck, UserRound, type LucideIcon } from "lucide-react";

import type { MessageKey } from "./i18n";

export type NavItem = { href: string; label: MessageKey; icon: LucideIcon; keywords: string[] };
export type NavSection = { label: MessageKey; items: NavItem[] };

/**
 * Single source of truth for navigation (sidebar + command palette).
 * Only routes that actually exist are listed; each phase adds its modules here.
 */
export const navigation: NavSection[] = [
  {
    label: "nav.section.platform",
    items: [
      { href: "/", label: "nav.status", icon: Activity, keywords: ["health", "status", "permissions", "api"] },
      { href: "/design", label: "nav.design", icon: Palette, keywords: ["tokens", "colors", "components", "ui"] },
    ],
  },
  {
    label: "nav.section.account",
    items: [
      { href: "/account", label: "nav.profile", icon: UserRound, keywords: ["profile", "name", "language", "timezone"] },
      {
        href: "/account/security",
        label: "nav.security",
        icon: ShieldCheck,
        keywords: ["password", "mfa", "2fa", "two-factor", "sessions", "devices"],
      },
    ],
  },
];

/** Longest-prefix match so /account/security does not also highlight /account. */
export function activeHref(pathname: string): string | undefined {
  const all = navigation.flatMap((s) => s.items.map((i) => i.href));
  return all
    .filter((h) => (h === "/" ? pathname === "/" : pathname === h || pathname.startsWith(`${h}/`)))
    .sort((a, b) => b.length - a.length)[0];
}
