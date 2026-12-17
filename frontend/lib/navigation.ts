import { Activity, Palette, type LucideIcon } from "lucide-react";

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
];
