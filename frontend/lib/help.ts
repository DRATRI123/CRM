/**
 * In-app help: what each section is for, how to use it and example uses.
 * Keyed by the section's navigation href (see `activeHref`), so a detail page
 * (a lead, a quotation) shows the help of its list.
 *
 * Written in English; the help panel's own labels follow the chosen language.
 */

import { activeHref } from "./navigation";

export type HelpTopic = {
  /** Navigation href this topic belongs to. */
  href: string;
  title: string;
  /** What the section is for, in a sentence or two. */
  purpose: string;
  /** How to use it, in order. */
  steps: string[];
  /** Concrete examples from real businesses. */
  useCases: string[];
  tips?: string[];
};

export type HelpGroup = { title: string; topics: HelpTopic[] };

export const HELP_INTRO = {
  title: "What Ledger is for",
  body: [
    "Ledger is one place to run a business with more than one person in it: the enquiries that come in, the customers you serve, the quotations and orders that bring money in, the work your team does, and the people who do it.",
    "It suits clinics and Ayurvedic practices, traders and distributors, advisory and consulting firms, agencies, manufacturers and service businesses. One sign-in can belong to several companies, and each company's data is kept completely apart.",
    "Everything is controlled by roles: each person sees and changes only what their role allows, and every change is recorded in the activity log.",
  ],
  start: [
    "Create your company (the first screen after signing in), with its name, currency and time zone.",
    "Add your branches and departments under Organisation, if you have more than one location or team.",
    "Invite your team from Invitations and give each person a role (Owner, Admin, Manager, Employee or your own).",
    "Bring in your existing customers with CRM → Import (a spreadsheet) or add them one by one.",
    "Set up your sales pipeline stages and start recording leads, deals and quotations.",
    "Set up email (so invitations, password resets and reminders go out) and, if you like, Sign in with Google and the AI assistant.",
  ],
};

const topics: HelpTopic[] = [
  {
    href: "/",
    title: "Overview",
    purpose: "Your starting page: the companies you belong to, recent activity and shortcuts to what needs attention.",
    steps: [
      "Pick the company you want to work in from the company switcher at the top of the sidebar.",
      "Use the search box (Ctrl+K or ⌘K) to jump to any page or record by typing a few letters.",
      "Open a section from the sidebar; it only shows what your role allows.",
    ],
    useCases: [
      "An owner with a clinic and a separate pharmacy switches between the two companies with one sign-in.",
      "A manager opens Ledger in the morning and goes straight to the items waiting for them.",
    ],
  },
  {
    href: "/assistant",
    title: "AI assistant",
    purpose: "Ask questions about your business in plain language and get answers from your own data — summaries, comparisons and next steps.",
    steps: [
      "Type a question, such as \"Which leads have not been contacted this week?\" or \"Summarise this month's sales by branch\".",
      "Read the answer; it only uses data you are allowed to see.",
      "Ask a follow-up to narrow it down, or open the records it mentions.",
    ],
    useCases: [
      "A clinic owner asks which patients are due for a follow-up visit.",
      "A sales head asks which deals are stuck in one stage for more than two weeks.",
      "A trader asks for this quarter's top customers by order value.",
    ],
    tips: ["It needs an AI key, which the server administrator adds on the Server setup page. Without it, everything else still works."],
  },
  {
    href: "/dashboards",
    title: "Dashboards",
    purpose: "Live charts and numbers from leads, sales, work and people, with forecasts. Each person sees only the figures they may.",
    steps: [
      "Open a ready-made dashboard, or create a new one.",
      "Add widgets: pick a measure (count of leads, order value, hours…), a grouping (by stage, branch, month…) and a chart type.",
      "Use the date range and filters at the top; share the dashboard with roles that should see it.",
    ],
    useCases: [
      "Weekly review: new leads by source, conversion by salesperson and revenue against target.",
      "A clinic tracks new patients per month and which referral sources bring them.",
      "An owner watches next month's forecast before deciding on stock or hiring.",
    ],
  },
  {
    href: "/approvals",
    title: "Approvals",
    purpose: "Requests waiting for your decision, raised by automations: discounts above a limit, large orders, expenses and similar.",
    steps: [
      "Open a request to see what is asked and the record it is about.",
      "Approve or reject, with a comment if useful.",
      "The workflow that asked carries on (or stops) as soon as you decide.",
    ],
    useCases: [
      "A salesperson offers 18% off; the sales manager approves it before the quotation can be sent.",
      "Orders above ₹5 lakh wait for the owner's approval.",
    ],
  },
  {
    href: "/documents",
    title: "Documents",
    purpose: "The company's shared files — licences, certificates, policies and templates — with versions and expiry reminders.",
    steps: [
      "Upload a file, give it a category and, if it expires, its expiry date.",
      "Upload a new version when it is renewed; older versions are kept.",
      "Files about one customer, deal, project or employee are attached on that record instead.",
    ],
    useCases: [
      "A clinic keeps its drug licence and registration certificates, and is reminded 30 and 7 days before they expire.",
      "An Ayurvedic manufacturer keeps GMP and FSSAI certificates in one place.",
      "HR keeps the leave policy and employee handbook where everyone can read them.",
    ],
  },
  {
    href: "/notifications",
    title: "Notifications",
    purpose: "Tasks given to you, approvals waiting for you, leave decisions and expiring documents — and which of them also come by email.",
    steps: [
      "Open a notification to go to its record; it is then marked as read.",
      "Use \"Mark all as read\" to clear the list, or dismiss single items.",
      "Choose which kinds also arrive by email.",
    ],
    useCases: ["A doctor gets an email when a new follow-up task is assigned to them.", "A manager sees all pending leave requests in one place."],
  },
  {
    href: "/organisation/people",
    title: "People",
    purpose: "Everyone in this company: their branch, department, manager and role.",
    steps: [
      "Open a person to change their role, branch, department or manager.",
      "Use the search and filters to find people by name, branch or department.",
      "Add new people from Invitations.",
    ],
    useCases: ["Move a receptionist to the new branch.", "Give a senior salesperson the Manager role so they can see their team's deals."],
  },
  {
    href: "/organisation/invitations",
    title: "Invitations",
    purpose: "Invite people to this company by email, with the role they will have.",
    steps: [
      "Enter the email address and choose a role (and branch or department if needed).",
      "They receive a link valid for 7 days; they sign in or create an account and join.",
      "Resend or cancel invitations that are still pending.",
    ],
    useCases: ["Invite your clinic's front-desk staff as Employees.", "Invite your accountant with a read-only role."],
    tips: ["Email must be set up for invitations to arrive. Otherwise copy the link and send it yourself."],
  },
  {
    href: "/organisation/branches",
    title: "Branches",
    purpose: "Your locations. Records, people and numbers can be split by branch, and access can be limited to one branch.",
    steps: ["Add a branch with a short unique code (it appears on documents).", "Set its address and contact details.", "Place people and records in it."],
    useCases: ["A chain of three clinics in Ahmedabad, Surat and Vadodara.", "A distributor with a head office and two warehouses."],
  },
  {
    href: "/organisation/departments",
    title: "Departments",
    purpose: "Teams within the company or within a branch, used for placement, reporting and access.",
    steps: ["Add a department, for the whole company or one branch.", "Place people in it from People."],
    useCases: ["Sales, Accounts, Panchakarma and Pharmacy departments in an Ayurvedic centre."],
  },
  {
    href: "/organisation/chart",
    title: "Org chart",
    purpose: "Who reports to whom, drawn from the managers set on the People page.",
    steps: ["Set each person's manager in People.", "Open the chart to see the structure; click a person to open them."],
    useCases: ["Check that every salesperson has a team lead before setting team targets."],
  },
  {
    href: "/organisation/roles",
    title: "Roles",
    purpose: "What each role is allowed to see and do. Built-in roles cover most needs; you can make your own.",
    steps: [
      "Open a role to see its permissions.",
      "Create a custom role and tick what it may do (view, create, edit, delete, per module) and how far (own records, team, branch, company).",
      "Assign roles to people from People.",
    ],
    useCases: ["A \"Front desk\" role that can add patients and appointments but cannot see sales figures.", "An \"Auditor\" role that can view everything and change nothing."],
  },
  {
    href: "/organisation/activity",
    title: "Activity",
    purpose: "The audit log: every change in this company, who made it and when, with the before and after.",
    steps: ["Filter by person, record type or date.", "Open an entry to see exactly what changed."],
    useCases: ["Find out who changed a customer's phone number.", "Review what a departing employee did in their last week."],
  },
  {
    href: "/integrations",
    title: "Integrations",
    purpose: "Connect other systems: API keys for your own scripts, webhooks that tell other apps about changes, and SMS or WhatsApp for messaging customers.",
    steps: [
      "API keys: create one, choose read-only or read-write, copy it once and use it as a Bearer token.",
      "Webhooks: give a URL and the events to send (for example lead.created); send a test and watch deliveries.",
      "Messaging: enter your Twilio or WhatsApp Business details to send messages from records and automations.",
    ],
    useCases: [
      "Your website's enquiry form creates leads through the API.",
      "A webhook posts every new order to your accounting system.",
      "Patients get a WhatsApp reminder the day before their appointment.",
    ],
    tips: ["The \"Setup\" tab shows which services (email, Google sign-in, AI, storage) the server has, and how to set up the missing ones."],
  },
  {
    href: "/setup",
    title: "Server setup",
    purpose: "Connect the services every company on this server shares: email sending, Sign in with Google and the AI assistant. Only the server administrator (the first account created) sees this page.",
    steps: [
      "Email: pick your provider (Gmail, Outlook, Zoho...), enter the mailbox address and its password (an App Password for Gmail), and a test address. Saving sends the test first, so a wrong password is caught straight away.",
      "Google: create a Web OAuth client in Google Cloud, paste the redirect URI shown on the page, then paste the Client ID and secret here. Saving asks Google to confirm the pair, so a wrong secret is caught straight away.",
      "AI assistant: paste an Anthropic API key (it starts with sk-ant-). Saving asks Anthropic to confirm the key.",
    ],
    useCases: [
      "A clinic sends appointment reminders and password resets from its own Gmail address.",
      "Staff sign in with their Google Workspace account instead of a separate password.",
    ],
    tips: [
      "Passwords and keys are stored encrypted and never shown again; leave a password blank to keep the saved one.",
      "Values saved here win over the settings file; Remove goes back to the settings file.",
      "Google sign-in says \"Access blocked\"? Add your Gmail as a test user on Google's OAuth consent screen (Audience), or publish the app.",
      "Lost the administrator account? On the server run \"crm-api make-admin you@example.com\".",
    ],
  },
  {
    href: "/organisation/settings",
    title: "Company settings",
    purpose: "The company's identity and defaults: name, logo, brand colour, tax numbers, currency and time zone.",
    steps: ["Fill in the legal name, GST/tax number and address (they appear on quotations).", "Pick the brand colour that marks this company in the switcher and on documents.", "Check the currency and time zone used for amounts and dates."],
    useCases: ["Show your clinic's logo and GSTIN on every quotation.", "Set the brand colour so staff with several companies always know which one they are in."],
  },
  {
    href: "/crm",
    title: "CRM overview",
    purpose: "Where your enquiries and customers stand today: new leads, follow-ups due, conversion and sources.",
    steps: ["Look at follow-ups due today first.", "Click any number to open the matching list.", "Use Leads and Customers for the day-to-day work."],
    useCases: ["A morning check of how many enquiries came in yesterday and who is following them up."],
  },
  {
    href: "/crm/leads",
    title: "Leads",
    purpose: "Every enquiry before it becomes a customer: who it is, where it came from, who owns it and how warm it is.",
    steps: [
      "Add a lead (or let the website, import or API add them).",
      "Assign an owner, set its status and the next follow-up date; log calls and notes on it.",
      "When it is won, convert it into a new customer, or attach it to an existing one; the lead is kept read-only for reference.",
    ],
    useCases: [
      "A patient enquires about Panchakarma by phone; the receptionist records it and schedules a call-back.",
      "Leads from a trade fair are imported from a spreadsheet and shared out round-robin by an automation.",
      "An investment advisory tracks prospects from webinars until they open an account.",
    ],
    tips: ["Use tags and sources so you can later see which channels bring the best customers."],
  },
  {
    href: "/crm/customers",
    title: "Customers",
    purpose: "People and businesses you serve, with contacts, addresses, history, deals, orders, files and notes in one place.",
    steps: [
      "Open a customer to see everything about them on one page.",
      "Add contacts (for a business), notes, tasks and files.",
      "Create a deal or quotation straight from the customer.",
    ],
    useCases: [
      "A clinic keeps each patient's visits, treatments and follow-ups on their record.",
      "A distributor sees a retailer's orders, outstanding quotations and contacts before calling.",
    ],
  },
  {
    href: "/crm/settings",
    title: "CRM settings",
    purpose: "The lists the CRM uses: lead sources, segments and tags.",
    steps: ["Add the sources you get enquiries from.", "Create segments to group customers.", "Remove sources nobody uses."],
    useCases: ["Sources such as Walk-in, Website, Practo, Instagram and Referral.", "Segments such as Retail, Wholesale and Corporate."],
  },
  {
    href: "/sales",
    title: "Sales overview",
    purpose: "Pipeline health, quotations waiting on customers and this month's orders against target.",
    steps: ["Check the value and age of open deals.", "Chase quotations awaiting a reply.", "Compare orders with the month's target."],
    useCases: ["A weekly sales meeting starts from this page."],
  },
  {
    href: "/sales/pipeline",
    title: "Pipeline",
    purpose: "Every open deal on a board by stage. Drag a card to move it forward; values are totalled per stage.",
    steps: ["Create a deal with its value, customer and expected close date.", "Drag it from stage to stage as it progresses.", "Mark it won or lost (with the reason) when it is decided."],
    useCases: ["A B2B herbal supplier tracks hospital tenders from enquiry to purchase order.", "An agency tracks proposals from pitch to signed contract."],
  },
  {
    href: "/sales/quotes",
    title: "Quotations",
    purpose: "Draft, send and track quotations with exact totals, discounts and taxes.",
    steps: ["Create a quotation for a customer and add lines (item, quantity, price, discount, tax).", "Print it or save it as a PDF to send; mark it accepted when the customer agrees.", "Convert an accepted quotation into a sales order."],
    useCases: ["A Panchakarma package quote with GST.", "A wholesale price quote for 500 units with a volume discount."],
  },
  {
    href: "/sales/orders",
    title: "Sales orders",
    purpose: "Confirmed orders: what was sold, what is still to deliver and what has been fulfilled.",
    steps: ["Create an order (or convert an accepted quotation).", "Mark it fulfilled once everything is delivered.", "Cancel it with a reason if the customer backs out; it then stops counting towards targets."],
    useCases: ["Track which orders to a pharmacy chain are still waiting for delivery."],
  },
  {
    href: "/sales/targets",
    title: "Targets & commission",
    purpose: "Set sales targets per person and period, see achievement and work out commission.",
    steps: ["Add a target for a person and period (month or quarter).", "Set the commission rule.", "Watch achievement update as orders come in."],
    useCases: ["Monthly targets for field representatives with 2% commission above target."],
  },
  {
    href: "/sales/settings",
    title: "Sales settings",
    purpose: "Your pipelines and their stages, with the win probability of each stage.",
    steps: ["Edit the default pipeline's stages to match how you sell.", "Add another pipeline for a product line that sells differently."],
    useCases: ["One pipeline for retail patients and one for corporate wellness contracts."],
  },
  {
    href: "/work",
    title: "My work",
    purpose: "Your day: what is due, what is late and where your time went this week.",
    steps: ["Start with overdue and today's tasks.", "Start a timer on what you are doing.", "Open Tasks or Projects for the full picture."],
    useCases: ["A consultant sees today's client tasks and logs the hours spent on each."],
  },
  {
    href: "/work/tasks",
    title: "Tasks",
    purpose: "Everything assigned to you or your team, as a list or a board, with due dates, priorities and dependencies.",
    steps: ["Create a task, assign it and set a due date.", "Move it through To do, In progress and Done.", "Link it to a customer, deal or project so it shows there too."],
    useCases: ["Follow-up calls after a medical camp.", "A checklist for opening a new branch."],
  },
  {
    href: "/work/projects",
    title: "Projects",
    purpose: "Group work for a customer or goal, with milestones and a timeline.",
    steps: ["Create a project and add its tasks and milestones.", "Give tasks start and due dates to see the timeline.", "Track progress as tasks are done."],
    useCases: ["Setting up a new clinic: licences, fit-out, hiring, launch.", "An implementation project for a corporate client."],
  },
  {
    href: "/work/calendar",
    title: "Calendar",
    purpose: "Tasks by due date on a calendar.",
    steps: ["Move between months with the arrows.", "Click a day to plan a task due that day.", "Open a task to change its due date."],
    useCases: ["Plan the coming week's follow-up visits."],
  },
  {
    href: "/work/time",
    title: "Timesheet",
    purpose: "Hours per task and day, from timers and from entries logged by hand.",
    steps: ["Start and stop timers on tasks, or log hours by hand.", "Review your week, or everyone's if you manage a team.", "Move between weeks to compare."],
    useCases: ["A consultancy bills clients for hours logged against their projects."],
  },
  {
    href: "/modules",
    title: "Custom modules",
    purpose: "Track anything else your business needs — suppliers, batches, assets, visits, prescriptions — with your own fields and forms, without code.",
    steps: ["Create a module and add fields (text, number, date, choice, link to customer…).", "Add records through the form it makes.", "Filter, save views and use the module in automations and dashboards."],
    useCases: ["Herb batches with supplier, lot number and expiry.", "Equipment with service dates.", "Stock-market watchlists with entry price, target and stop-loss."],
  },
  {
    href: "/automation",
    title: "Automation",
    purpose: "When something happens to a record, do the follow-up for you: create tasks, send emails, assign owners, update fields or ask for approval.",
    steps: [
      "Create a workflow and pick the trigger (for example \"lead created\" or \"deal moved to stage\").",
      "Add conditions (only leads from the website, only orders above an amount).",
      "Add actions in order, switch it on and watch its runs.",
    ],
    useCases: [
      "Every new lead is assigned round-robin and gets a welcome email.",
      "A follow-up task is created 7 days after a patient's treatment ends.",
      "Discounts above 15% wait for manager approval.",
    ],
  },
  {
    href: "/hr/employee",
    title: "My profile (HR)",
    purpose: "Your employee details: personal information, emergency contacts, job and documents.",
    steps: ["Keep your contact and emergency details up to date.", "See your job title, manager and joining date."],
    useCases: ["HR collects emergency contacts from every staff member."],
  },
  {
    href: "/hr/attendance",
    title: "Attendance",
    purpose: "Check in when you start and check out when you leave; managers see their team's attendance and lateness.",
    steps: ["Press Check in at the start of the day and Check out at the end.", "Managers review the team view and correct mistakes."],
    useCases: ["Clinic staff check in at the front desk computer or on their phone."],
  },
  {
    href: "/hr/leave",
    title: "Leave",
    purpose: "Request leave, see your balance, and (for managers) approve or reject requests.",
    steps: ["Request leave with the dates and type; weekly days off and holidays are not counted.", "Your manager approves or rejects; you are notified.", "See balances and history."],
    useCases: ["A therapist requests three days of casual leave; the manager approves from Notifications."],
  },
  {
    href: "/hr/holidays",
    title: "Holidays",
    purpose: "Company-wide and branch holidays. Leave never counts them.",
    steps: ["Add the year's holidays, for all branches or one.", "Everyone sees them on their calendar."],
    useCases: ["Diwali, Uttarayan and Independence Day for all branches; a local festival for one branch."],
  },
  {
    href: "/hr/shifts",
    title: "Shifts",
    purpose: "Working hours, the grace period for late check-ins and weekly days off.",
    steps: ["Create shifts (for example Morning 9–5, Evening 2–10).", "Set grace minutes and weekly offs.", "Assign people to shifts."],
    useCases: ["A hospital with morning and evening OPD shifts and a weekly off on Sunday."],
  },
  {
    href: "/status",
    title: "System status",
    purpose: "Whether the server and its services are working, and which permissions you have in this company.",
    steps: ["Check the services list when something seems wrong.", "See your own permissions to understand why something is hidden."],
    useCases: ["Before calling support, check whether the AI service or email is reachable."],
  },
  {
    href: "/account",
    title: "Your profile",
    purpose: "Your name, language, time zone and how the app looks.",
    steps: ["Change your name and photo.", "Pick English, ગુજરાતી or हिन्दी, and your time zone."],
    useCases: ["A staff member switches the app to Gujarati."],
  },
  {
    href: "/account/security",
    title: "Security",
    purpose: "Your password, two-step verification and the devices signed in to your account.",
    steps: ["Turn on two-step verification with an authenticator app and keep the recovery codes safe.", "Change your password.", "Sign out devices you do not recognise."],
    useCases: ["An owner turns on two-step verification because the account can see all finances."],
  },
];

const BY_HREF = new Map(topics.map((t) => [t.href, t]));

/** Help for a page, by its path (detail pages use their list's help). */
export function helpFor(pathname: string): HelpTopic | undefined {
  const exact = BY_HREF.get(pathname.replace(/\/$/, "") || "/");
  if (exact) return exact;
  const href = activeHref(pathname);
  return href ? BY_HREF.get(href) : undefined;
}

/** Every topic, in the order of the navigation sections. */
export function helpGroups(): HelpGroup[] {
  const group = (title: string, prefixes: string[]) => ({
    title,
    topics: topics.filter((t) => prefixes.some((p) => (p === "/" ? t.href === "/" : t.href === p || t.href.startsWith(`${p}/`)))),
  });
  return [
    group("Workspace", ["/", "/assistant", "/dashboards", "/approvals", "/documents", "/notifications"]),
    group("Customers & sales", ["/crm", "/sales"]),
    group("Work", ["/work"]),
    group("Modules & automation", ["/modules", "/automation"]),
    group("People & time", ["/hr"]),
    group("Organisation", ["/organisation", "/integrations"]),
    group("Account & system", ["/account", "/setup", "/status"]),
  ];
}

export const allHelpTopics = topics;
