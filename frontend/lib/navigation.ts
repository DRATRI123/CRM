import {
  Activity,
  CalendarCheck2,
  CalendarDays,
  Clock3,
  IdCard,
  Timer,
  Workflow,
  Building2,
  History,
  KeyRound,
  LayoutDashboard,
  MailPlus,
  Network,
  Palette,
  Settings2,
  ShieldCheck,
  UserRound,
  Users,
  type LucideIcon,
} from "lucide-react";

import type { MessageKey } from "./i18n";

export type NavItem = {
  href: string;
  label: MessageKey;
  icon: LucideIcon;
  keywords: string[];
  /** Hidden unless the active company grants this permission (cosmetic; the API enforces). */
  permission?: string;
};
export type NavSection = { label: MessageKey; items: NavItem[] };

/**
 * Single source of truth for navigation (sidebar + command palette).
 * Only routes that actually exist are listed; each phase adds its modules here.
 */
export const navigation: NavSection[] = [
  {
    label: "nav.section.workspace",
    items: [{ href: "/", label: "nav.overview", icon: LayoutDashboard, keywords: ["home", "dashboard", "overview", "companies"] }],
  },
  {
    label: "nav.section.organisation",
    items: [
      { href: "/organisation/people", label: "nav.people", icon: Users, keywords: ["members", "employees", "staff", "team"], permission: "company.members.view" },
      { href: "/organisation/invitations", label: "nav.invitations", icon: MailPlus, keywords: ["invite", "join", "email"], permission: "company.members.create" },
      { href: "/organisation/branches", label: "nav.branches", icon: Building2, keywords: ["offices", "locations", "headquarters"], permission: "company.branches.view" },
      { href: "/organisation/departments", label: "nav.departments", icon: Network, keywords: ["teams", "divisions", "structure"], permission: "company.departments.view" },
      { href: "/organisation/chart", label: "nav.chart", icon: Workflow, keywords: ["org chart", "hierarchy", "reporting", "managers"], permission: "company.members.view" },
      { href: "/organisation/roles", label: "nav.roles", icon: KeyRound, keywords: ["permissions", "access", "rbac"], permission: "company.roles.view" },
      { href: "/organisation/activity", label: "nav.activity", icon: History, keywords: ["audit", "log", "history", "changes"], permission: "audit.logs.view" },
      { href: "/organisation/settings", label: "nav.companySettings", icon: Settings2, keywords: ["company", "profile", "branding", "gst", "tax"], permission: "company.profile.view" },
    ],
  },
  {
    label: "nav.section.hr",
    items: [
      { href: "/hr/employee", label: "nav.myProfile", icon: IdCard, keywords: ["employee", "profile", "emergency", "salary", "payslip"] },
      { href: "/hr/attendance", label: "nav.attendance", icon: Timer, keywords: ["check in", "check out", "clock", "punch", "hours", "late"] },
      { href: "/hr/leave", label: "nav.leave", icon: CalendarCheck2, keywords: ["leave", "vacation", "time off", "absence", "approve"] },
      { href: "/hr/holidays", label: "nav.holidays", icon: CalendarDays, keywords: ["holidays", "calendar", "festival", "diwali"] },
      { href: "/hr/shifts", label: "nav.shifts", icon: Clock3, keywords: ["shift", "timing", "schedule", "weekly off"] },
    ],
  },
  {
    label: "nav.section.platform",
    items: [
      { href: "/status", label: "nav.status", icon: Activity, keywords: ["health", "status", "permissions", "api"] },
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

/** Navigation filtered to what the caller may open; empty sections are dropped. */
export function visibleNavigation(can: (permission: string) => boolean): NavSection[] {
  return navigation
    .map((s) => ({ ...s, items: s.items.filter((i) => !i.permission || can(i.permission)) }))
    .filter((s) => s.items.length > 0);
}

/** Longest-prefix match so /account/security does not also highlight /account. */
export function activeHref(pathname: string): string | undefined {
  const all = navigation.flatMap((s) => s.items.map((i) => i.href));
  return all
    .filter((h) => (h === "/" ? pathname === "/" : pathname === h || pathname.startsWith(`${h}/`)))
    .sort((a, b) => b.length - a.length)[0];
}
