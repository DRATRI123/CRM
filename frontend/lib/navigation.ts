import {
  Bell,
  Plug,
  FolderOpen,
  Activity,
  PieChart,
  Sparkles,
  Stamp,
  Zap,
  Blocks,
  CalendarRange,
  CheckSquare,
  FolderKanban,
  Hourglass,
  ListChecks,
  BarChart3,
  FileText,
  KanbanSquare,
  Package,
  Target,
  Cog,
  Contact,
  Gauge,
  Magnet,
  SlidersHorizontal,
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
  LifeBuoy,
  ServerCog,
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
/** Pseudo-permission: only the server administrator sees the item. */
export const PLATFORM_ADMIN = "platform.admin";

export const navigation: NavSection[] = [
  {
    label: "nav.section.workspace",
    items: [
      { href: "/", label: "nav.overview", icon: LayoutDashboard, keywords: ["home", "dashboard", "overview", "companies"] },
      { href: "/assistant", label: "nav.assistant", icon: Sparkles, keywords: ["assistant", "ai", "ask", "question", "chat", "report", "summary", "insights"], permission: "ai.assistant.view" },
      { href: "/dashboards", label: "nav.dashboards", icon: PieChart, keywords: ["dashboards", "analytics", "reports", "charts", "kpi", "forecast", "bi"], permission: "analytics.dashboards.view" },
      { href: "/approvals", label: "nav.approvals", icon: Stamp, keywords: ["approvals", "approve", "reject", "inbox", "sign off"] },
      { href: "/documents", label: "nav.documents", icon: FolderOpen, keywords: ["documents", "files", "library", "upload", "licence", "certificate", "contract", "expiry"], permission: "documents.files.view" },
      { href: "/notifications", label: "nav.notifications", icon: Bell, keywords: ["notifications", "alerts", "inbox", "email preferences", "reminders"] },
    ],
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
      { href: "/integrations", label: "nav.integrations", icon: Plug, keywords: ["integrations", "api", "api key", "webhook", "sms", "whatsapp", "twilio", "developer"], permission: "integrations.api_keys.create" },
      { href: "/organisation/settings", label: "nav.companySettings", icon: Settings2, keywords: ["company", "profile", "branding", "gst", "tax"], permission: "company.profile.view" },
    ],
  },
  {
    label: "nav.section.crm",
    items: [
      { href: "/crm", label: "nav.crmOverview", icon: Gauge, keywords: ["crm", "pipeline", "sales", "summary"] },
      { href: "/crm/leads", label: "nav.leads", icon: Magnet, keywords: ["leads", "prospects", "enquiries", "inquiry", "follow up"], permission: "crm.leads.view" },
      { href: "/crm/customers", label: "nav.customers", icon: Contact, keywords: ["customers", "clients", "patients", "accounts", "contacts"], permission: "crm.customers.view" },
      { href: "/crm/settings", label: "nav.crmSettings", icon: SlidersHorizontal, keywords: ["lead sources", "segments", "tags"], permission: "crm.customers.view" },
    ],
  },
  {
    label: "nav.section.sales",
    items: [
      { href: "/sales", label: "nav.salesOverview", icon: BarChart3, keywords: ["sales", "revenue", "kpi", "summary"], permission: "sales.opportunities.view" },
      { href: "/sales/pipeline", label: "nav.pipeline", icon: KanbanSquare, keywords: ["pipeline", "deals", "opportunities", "kanban", "board"], permission: "sales.opportunities.view" },
      { href: "/sales/quotes", label: "nav.quotes", icon: FileText, keywords: ["quotation", "quote", "estimate", "proposal", "invoice"], permission: "sales.quotes.view" },
      { href: "/sales/orders", label: "nav.orders", icon: Package, keywords: ["orders", "sales order", "delivery", "fulfil"], permission: "sales.orders.view" },
      { href: "/sales/targets", label: "nav.targets", icon: Target, keywords: ["targets", "quota", "commission", "incentive"], permission: "sales.targets.view" },
      { href: "/sales/settings", label: "nav.salesSettings", icon: Cog, keywords: ["pipelines", "stages", "probability"], permission: "sales.pipelines.manage" },
    ],
  },
  {
    label: "nav.section.work",
    items: [
      { href: "/work", label: "nav.myWork", icon: CheckSquare, keywords: ["work", "today", "due", "my tasks", "summary"], permission: "work.tasks.view" },
      { href: "/work/tasks", label: "nav.tasks", icon: ListChecks, keywords: ["tasks", "todo", "kanban", "assignments"], permission: "work.tasks.view" },
      { href: "/work/projects", label: "nav.projects", icon: FolderKanban, keywords: ["projects", "milestones", "gantt", "timeline"], permission: "work.projects.view" },
      { href: "/work/calendar", label: "nav.workCalendar", icon: CalendarRange, keywords: ["calendar", "deadlines", "due dates", "schedule"], permission: "work.tasks.view" },
      { href: "/work/time", label: "nav.timesheet", icon: Hourglass, keywords: ["timesheet", "time tracking", "hours", "timer", "billable"], permission: "work.tasks.view" },
    ],
  },
  {
    label: "nav.section.custom",
    items: [
      { href: "/modules", label: "nav.modules", icon: Blocks, keywords: ["modules", "custom", "no-code", "builder", "fields", "forms", "records"], permission: "custom.records.view" },
      { href: "/automation", label: "nav.automation", icon: Zap, keywords: ["automation", "workflow", "trigger", "rules", "follow up", "round robin", "email"], permission: "automation.workflows.view" },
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
      { href: "/setup", label: "nav.serverSetup", icon: ServerCog, keywords: ["setup", "email", "smtp", "gmail", "google", "sign in", "ai", "api key", "anthropic", "settings", "server"], permission: PLATFORM_ADMIN },
      { href: "/help", label: "nav.help", icon: LifeBuoy, keywords: ["help", "guide", "how to", "manual", "tutorial", "use case", "info"] },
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
export function visibleNavigation(can: (permission: string) => boolean, platformAdmin = false): NavSection[] {
  const allowed = (p: string) => (p === PLATFORM_ADMIN ? platformAdmin : can(p));
  return navigation
    .map((s) => ({ ...s, items: s.items.filter((i) => !i.permission || allowed(i.permission)) }))
    .filter((s) => s.items.length > 0);
}

/** Detail pages that belong to a list in the navigation. */
const DETAIL_PARENTS: Record<string, string> = {
  "/crm/lead": "/crm/leads",
  "/crm/customer": "/crm/customers",
  "/sales/opportunity": "/sales/pipeline",
  "/sales/quote": "/sales/quotes",
  "/sales/order": "/sales/orders",
  "/work/project": "/work/projects",
  "/work/task": "/work/tasks",
  "/modules/records": "/modules",
  "/modules/record": "/modules",
  "/modules/build": "/modules",
  "/automation/workflow": "/automation",
  "/automation/run": "/automation",
  "/dashboards/view": "/dashboards",
};

/** Longest-prefix match so /account/security does not also highlight /account. */
export function activeHref(pathname: string): string | undefined {
  const parent = DETAIL_PARENTS[pathname.replace(/\/$/, "")];
  if (parent) return parent;
  const all = navigation.flatMap((s) => s.items.map((i) => i.href));
  return all
    .filter((h) => (h === "/" ? pathname === "/" : pathname === h || pathname.startsWith(`${h}/`)))
    .sort((a, b) => b.length - a.length)[0];
}
