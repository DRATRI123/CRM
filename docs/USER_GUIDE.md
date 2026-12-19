# Ledger CRM — user guide

The same text is inside the app: the **i** next to every page title, and **Help & guide** in the sidebar.

## What Ledger is for

Ledger is one place to run a business with more than one person in it: the enquiries that come in, the customers you serve, the quotations and orders that bring money in, the work your team does, and the people who do it.

It suits clinics and Ayurvedic practices, traders and distributors, advisory and consulting firms, agencies, manufacturers and service businesses. One sign-in can belong to several companies, and each company's data is kept completely apart.

Everything is controlled by roles: each person sees and changes only what their role allows, and every change is recorded in the activity log.

## Getting started

1. Create your company (the first screen after signing in), with its name, currency and time zone.
2. Add your branches and departments under Organisation, if you have more than one location or team.
3. Invite your team from Invitations and give each person a role (Owner, Admin, Manager, Employee or your own).
4. Bring in your existing customers with CRM → Import (a spreadsheet) or add them one by one.
5. Set up your sales pipeline stages and start recording leads, deals and quotations.
6. Set up email (so invitations, password resets and reminders go out) and, if you like, Sign in with Google and the AI assistant.

## Workspace

### Overview (`/`)

Your starting page: the companies you belong to, recent activity and shortcuts to what needs attention.

**How to use it**

1. Pick the company you want to work in from the company switcher at the top of the sidebar.
2. Use the search box (Ctrl+K or ⌘K) to jump to any page or record by typing a few letters.
3. Open a section from the sidebar; it only shows what your role allows.

**Examples**

- An owner with a clinic and a separate pharmacy switches between the two companies with one sign-in.
- A manager opens Ledger in the morning and goes straight to the items waiting for them.

### AI assistant (`/assistant`)

Ask questions about your business in plain language and get answers from your own data — summaries, comparisons and next steps.

**How to use it**

1. Type a question, such as "Which leads have not been contacted this week?" or "Summarise this month's sales by branch".
2. Read the answer; it only uses data you are allowed to see.
3. Ask a follow-up to narrow it down, or open the records it mentions.

**Examples**

- A clinic owner asks which patients are due for a follow-up visit.
- A sales head asks which deals are stuck in one stage for more than two weeks.
- A trader asks for this quarter's top customers by order value.

> It needs an AI key, which the server administrator adds on the Server setup page. Without it, everything else still works.

### Dashboards (`/dashboards`)

Live charts and numbers from leads, sales, work and people, with forecasts. Each person sees only the figures they may.

**How to use it**

1. Open a ready-made dashboard, or create a new one.
2. Add widgets: pick a measure (count of leads, order value, hours…), a grouping (by stage, branch, month…) and a chart type.
3. Use the date range and filters at the top; share the dashboard with roles that should see it.

**Examples**

- Weekly review: new leads by source, conversion by salesperson and revenue against target.
- A clinic tracks new patients per month and which referral sources bring them.
- An owner watches next month's forecast before deciding on stock or hiring.

### Approvals (`/approvals`)

Requests waiting for your decision, raised by automations: discounts above a limit, large orders, expenses and similar.

**How to use it**

1. Open a request to see what is asked and the record it is about.
2. Approve or reject, with a comment if useful.
3. The workflow that asked carries on (or stops) as soon as you decide.

**Examples**

- A salesperson offers 18% off; the sales manager approves it before the quotation can be sent.
- Orders above ₹5 lakh wait for the owner's approval.

### Documents (`/documents`)

The company's shared files — licences, certificates, policies and templates — with versions and expiry reminders.

**How to use it**

1. Upload a file, give it a category and, if it expires, its expiry date.
2. Upload a new version when it is renewed; older versions are kept.
3. Files about one customer, deal, project or employee are attached on that record instead.

**Examples**

- A clinic keeps its drug licence and registration certificates, and is reminded 30 and 7 days before they expire.
- An Ayurvedic manufacturer keeps GMP and FSSAI certificates in one place.
- HR keeps the leave policy and employee handbook where everyone can read them.

### Notifications (`/notifications`)

Tasks given to you, approvals waiting for you, leave decisions and expiring documents — and which of them also come by email.

**How to use it**

1. Open a notification to go to its record; it is then marked as read.
2. Use "Mark all as read" to clear the list, or dismiss single items.
3. Choose which kinds also arrive by email.

**Examples**

- A doctor gets an email when a new follow-up task is assigned to them.
- A manager sees all pending leave requests in one place.

## Customers & sales

### CRM overview (`/crm`)

Where your enquiries and customers stand today: new leads, follow-ups due, conversion and sources.

**How to use it**

1. Look at follow-ups due today first.
2. Click any number to open the matching list.
3. Use Leads and Customers for the day-to-day work.

**Examples**

- A morning check of how many enquiries came in yesterday and who is following them up.

### Leads (`/crm/leads`)

Every enquiry before it becomes a customer: who it is, where it came from, who owns it and how warm it is.

**How to use it**

1. Add a lead (or let the website, import or API add them).
2. Assign an owner, set its status and the next follow-up date; log calls and notes on it.
3. When it is won, convert it into a new customer, or attach it to an existing one; the lead is kept read-only for reference.

**Examples**

- A patient enquires about Panchakarma by phone; the receptionist records it and schedules a call-back.
- Leads from a trade fair are imported from a spreadsheet and shared out round-robin by an automation.
- An investment advisory tracks prospects from webinars until they open an account.

> Use tags and sources so you can later see which channels bring the best customers.

### Customers (`/crm/customers`)

People and businesses you serve, with contacts, addresses, history, deals, orders, files and notes in one place.

**How to use it**

1. Open a customer to see everything about them on one page.
2. Add contacts (for a business), notes, tasks and files.
3. Create a deal or quotation straight from the customer.

**Examples**

- A clinic keeps each patient's visits, treatments and follow-ups on their record.
- A distributor sees a retailer's orders, outstanding quotations and contacts before calling.

### CRM settings (`/crm/settings`)

The lists the CRM uses: lead sources, segments and tags.

**How to use it**

1. Add the sources you get enquiries from.
2. Create segments to group customers.
3. Remove sources nobody uses.

**Examples**

- Sources such as Walk-in, Website, Practo, Instagram and Referral.
- Segments such as Retail, Wholesale and Corporate.

### Sales overview (`/sales`)

Pipeline health, quotations waiting on customers and this month's orders against target.

**How to use it**

1. Check the value and age of open deals.
2. Chase quotations awaiting a reply.
3. Compare orders with the month's target.

**Examples**

- A weekly sales meeting starts from this page.

### Pipeline (`/sales/pipeline`)

Every open deal on a board by stage. Drag a card to move it forward; values are totalled per stage.

**How to use it**

1. Create a deal with its value, customer and expected close date.
2. Drag it from stage to stage as it progresses.
3. Mark it won or lost (with the reason) when it is decided.

**Examples**

- A B2B herbal supplier tracks hospital tenders from enquiry to purchase order.
- An agency tracks proposals from pitch to signed contract.

### Quotations (`/sales/quotes`)

Draft, send and track quotations with exact totals, discounts and taxes.

**How to use it**

1. Create a quotation for a customer and add lines (item, quantity, price, discount, tax).
2. Print it or save it as a PDF to send; mark it accepted when the customer agrees.
3. Convert an accepted quotation into a sales order.

**Examples**

- A Panchakarma package quote with GST.
- A wholesale price quote for 500 units with a volume discount.

### Sales orders (`/sales/orders`)

Confirmed orders: what was sold, what is still to deliver and what has been fulfilled.

**How to use it**

1. Create an order (or convert an accepted quotation).
2. Mark it fulfilled once everything is delivered.
3. Cancel it with a reason if the customer backs out; it then stops counting towards targets.

**Examples**

- Track which orders to a pharmacy chain are still waiting for delivery.

### Targets & commission (`/sales/targets`)

Set sales targets per person and period, see achievement and work out commission.

**How to use it**

1. Add a target for a person and period (month or quarter).
2. Set the commission rule.
3. Watch achievement update as orders come in.

**Examples**

- Monthly targets for field representatives with 2% commission above target.

### Sales settings (`/sales/settings`)

Your pipelines and their stages, with the win probability of each stage.

**How to use it**

1. Edit the default pipeline's stages to match how you sell.
2. Add another pipeline for a product line that sells differently.

**Examples**

- One pipeline for retail patients and one for corporate wellness contracts.

## Work

### My work (`/work`)

Your day: what is due, what is late and where your time went this week.

**How to use it**

1. Start with overdue and today's tasks.
2. Start a timer on what you are doing.
3. Open Tasks or Projects for the full picture.

**Examples**

- A consultant sees today's client tasks and logs the hours spent on each.

### Tasks (`/work/tasks`)

Everything assigned to you or your team, as a list or a board, with due dates, priorities and dependencies.

**How to use it**

1. Create a task, assign it and set a due date.
2. Move it through To do, In progress and Done.
3. Link it to a customer, deal or project so it shows there too.

**Examples**

- Follow-up calls after a medical camp.
- A checklist for opening a new branch.

### Projects (`/work/projects`)

Group work for a customer or goal, with milestones and a timeline.

**How to use it**

1. Create a project and add its tasks and milestones.
2. Give tasks start and due dates to see the timeline.
3. Track progress as tasks are done.

**Examples**

- Setting up a new clinic: licences, fit-out, hiring, launch.
- An implementation project for a corporate client.

### Calendar (`/work/calendar`)

Tasks by due date on a calendar.

**How to use it**

1. Move between months with the arrows.
2. Click a day to plan a task due that day.
3. Open a task to change its due date.

**Examples**

- Plan the coming week's follow-up visits.

### Timesheet (`/work/time`)

Hours per task and day, from timers and from entries logged by hand.

**How to use it**

1. Start and stop timers on tasks, or log hours by hand.
2. Review your week, or everyone's if you manage a team.
3. Move between weeks to compare.

**Examples**

- A consultancy bills clients for hours logged against their projects.

## Modules & automation

### Custom modules (`/modules`)

Track anything else your business needs — suppliers, batches, assets, visits, prescriptions — with your own fields and forms, without code.

**How to use it**

1. Create a module and add fields (text, number, date, choice, link to customer…).
2. Add records through the form it makes.
3. Filter, save views and use the module in automations and dashboards.

**Examples**

- Herb batches with supplier, lot number and expiry.
- Equipment with service dates.
- Stock-market watchlists with entry price, target and stop-loss.

### Automation (`/automation`)

When something happens to a record, do the follow-up for you: create tasks, send emails, assign owners, update fields or ask for approval.

**How to use it**

1. Create a workflow and pick the trigger (for example "lead created" or "deal moved to stage").
2. Add conditions (only leads from the website, only orders above an amount).
3. Add actions in order, switch it on and watch its runs.

**Examples**

- Every new lead is assigned round-robin and gets a welcome email.
- A follow-up task is created 7 days after a patient's treatment ends.
- Discounts above 15% wait for manager approval.

## People & time

### My profile (HR) (`/hr/employee`)

Your employee details: personal information, emergency contacts, job and documents.

**How to use it**

1. Keep your contact and emergency details up to date.
2. See your job title, manager and joining date.

**Examples**

- HR collects emergency contacts from every staff member.

### Attendance (`/hr/attendance`)

Check in when you start and check out when you leave; managers see their team's attendance and lateness.

**How to use it**

1. Press Check in at the start of the day and Check out at the end.
2. Managers review the team view and correct mistakes.

**Examples**

- Clinic staff check in at the front desk computer or on their phone.

### Leave (`/hr/leave`)

Request leave, see your balance, and (for managers) approve or reject requests.

**How to use it**

1. Request leave with the dates and type; weekly days off and holidays are not counted.
2. Your manager approves or rejects; you are notified.
3. See balances and history.

**Examples**

- A therapist requests three days of casual leave; the manager approves from Notifications.

### Holidays (`/hr/holidays`)

Company-wide and branch holidays. Leave never counts them.

**How to use it**

1. Add the year's holidays, for all branches or one.
2. Everyone sees them on their calendar.

**Examples**

- Diwali, Uttarayan and Independence Day for all branches; a local festival for one branch.

### Shifts (`/hr/shifts`)

Working hours, the grace period for late check-ins and weekly days off.

**How to use it**

1. Create shifts (for example Morning 9–5, Evening 2–10).
2. Set grace minutes and weekly offs.
3. Assign people to shifts.

**Examples**

- A hospital with morning and evening OPD shifts and a weekly off on Sunday.

## Organisation

### People (`/organisation/people`)

Everyone in this company: their branch, department, manager and role.

**How to use it**

1. Open a person to change their role, branch, department or manager.
2. Use the search and filters to find people by name, branch or department.
3. Add new people from Invitations.

**Examples**

- Move a receptionist to the new branch.
- Give a senior salesperson the Manager role so they can see their team's deals.

### Invitations (`/organisation/invitations`)

Invite people to this company by email, with the role they will have.

**How to use it**

1. Enter the email address and choose a role (and branch or department if needed).
2. They receive a link valid for 7 days; they sign in or create an account and join.
3. Resend or cancel invitations that are still pending.

**Examples**

- Invite your clinic's front-desk staff as Employees.
- Invite your accountant with a read-only role.

> Email must be set up for invitations to arrive. Otherwise copy the link and send it yourself.

### Branches (`/organisation/branches`)

Your locations. Records, people and numbers can be split by branch, and access can be limited to one branch.

**How to use it**

1. Add a branch with a short unique code (it appears on documents).
2. Set its address and contact details.
3. Place people and records in it.

**Examples**

- A chain of three clinics in Ahmedabad, Surat and Vadodara.
- A distributor with a head office and two warehouses.

### Departments (`/organisation/departments`)

Teams within the company or within a branch, used for placement, reporting and access.

**How to use it**

1. Add a department, for the whole company or one branch.
2. Place people in it from People.

**Examples**

- Sales, Accounts, Panchakarma and Pharmacy departments in an Ayurvedic centre.

### Org chart (`/organisation/chart`)

Who reports to whom, drawn from the managers set on the People page.

**How to use it**

1. Set each person's manager in People.
2. Open the chart to see the structure; click a person to open them.

**Examples**

- Check that every salesperson has a team lead before setting team targets.

### Roles (`/organisation/roles`)

What each role is allowed to see and do. Built-in roles cover most needs; you can make your own.

**How to use it**

1. Open a role to see its permissions.
2. Create a custom role and tick what it may do (view, create, edit, delete, per module) and how far (own records, team, branch, company).
3. Assign roles to people from People.

**Examples**

- A "Front desk" role that can add patients and appointments but cannot see sales figures.
- An "Auditor" role that can view everything and change nothing.

### Activity (`/organisation/activity`)

The audit log: every change in this company, who made it and when, with the before and after.

**How to use it**

1. Filter by person, record type or date.
2. Open an entry to see exactly what changed.

**Examples**

- Find out who changed a customer's phone number.
- Review what a departing employee did in their last week.

### Integrations (`/integrations`)

Connect other systems: API keys for your own scripts, webhooks that tell other apps about changes, and SMS or WhatsApp for messaging customers.

**How to use it**

1. API keys: create one, choose read-only or read-write, copy it once and use it as a Bearer token.
2. Webhooks: give a URL and the events to send (for example lead.created); send a test and watch deliveries.
3. Messaging: enter your Twilio or WhatsApp Business details to send messages from records and automations.

**Examples**

- Your website's enquiry form creates leads through the API.
- A webhook posts every new order to your accounting system.
- Patients get a WhatsApp reminder the day before their appointment.

> The "Setup" tab shows which services (email, Google sign-in, AI, storage) the server has, and how to set up the missing ones.

### Company settings (`/organisation/settings`)

The company's identity and defaults: name, logo, brand colour, tax numbers, currency and time zone.

**How to use it**

1. Fill in the legal name, GST/tax number and address (they appear on quotations).
2. Pick the brand colour that marks this company in the switcher and on documents.
3. Check the currency and time zone used for amounts and dates.

**Examples**

- Show your clinic's logo and GSTIN on every quotation.
- Set the brand colour so staff with several companies always know which one they are in.

## Account & system

### Server setup (`/setup`)

Connect the services every company on this server shares: email sending, Sign in with Google and the AI assistant. Only the server administrator (the first account created) sees this page.

**How to use it**

1. Email: pick your provider (Gmail, Outlook, Zoho...), enter the mailbox address and its password (an App Password for Gmail), and a test address. Saving sends the test first, so a wrong password is caught straight away.
2. Google: create a Web OAuth client in Google Cloud, paste the redirect URI shown on the page, then paste the Client ID and secret here. Saving asks Google to confirm the pair, so a wrong secret is caught straight away.
3. AI assistant: paste an Anthropic API key (it starts with sk-ant-). Saving asks Anthropic to confirm the key.

**Examples**

- A clinic sends appointment reminders and password resets from its own Gmail address.
- Staff sign in with their Google Workspace account instead of a separate password.

> Passwords and keys are stored encrypted and never shown again; leave a password blank to keep the saved one.

> Values saved here win over the settings file; Remove goes back to the settings file.

> Google sign-in says "Access blocked"? Add your Gmail as a test user on Google's OAuth consent screen (Audience), or publish the app.

> Lost the administrator account? On the server run "crm-api make-admin you@example.com".

### System status (`/status`)

Whether the server and its services are working, and which permissions you have in this company.

**How to use it**

1. Check the services list when something seems wrong.
2. See your own permissions to understand why something is hidden.

**Examples**

- Before calling support, check whether the AI service or email is reachable.

### Your profile (`/account`)

Your name, language, time zone and how the app looks.

**How to use it**

1. Change your name and photo.
2. Pick English, ગુજરાતી or हिन्दी, and your time zone.

**Examples**

- A staff member switches the app to Gujarati.

### Security (`/account/security`)

Your password, two-step verification and the devices signed in to your account.

**How to use it**

1. Turn on two-step verification with an authenticator app and keep the recovery codes safe.
2. Change your password.
3. Sign out devices you do not recognise.

**Examples**

- An owner turns on two-step verification because the account can see all finances.
