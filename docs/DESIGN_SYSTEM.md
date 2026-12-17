# Design System — “Ledger”

The product's visual language. The live reference is the `/design` page of the web app; tokens are in `frontend/app/globals.css`.

## Principles

1. **Calm by default, loud only when it matters.** Warm paper neutrals and ink type carry 95% of the UI. Colour is reserved for action (Jade), brand moments and sensitive markers (Saffron), and status.
2. **Density with air.** Business users scan tables all day: compact 13–14 px text, generous row separation, no decorative chrome.
3. **Every module has a face.** Shared tokens and components, but each module gets a signature view (e.g. CRM pipeline board, HR org chart, workflow canvas, project timeline) rather than one generic table layout everywhere.
4. **Keyboard-first, touch-ready.** Everything reachable from the command palette (⌘K / Ctrl+K); 40 px+ hit targets on mobile.
5. **Multilingual from day one.** Inter + Noto Sans Gujarati + Noto Sans Devanagari; layouts never assume English string lengths; logical CSS properties for future RTL.

## Tokens

| Group | Tokens |
|---|---|
| Surfaces | `canvas` (app background), `surface` (cards), `surface-raised` (popovers, inputs), `surface-sunken` (table headers, hover), `border`, `border-strong` |
| Ink | `ink`, `ink-muted`, `ink-subtle` |
| Accent | `accent` Jade `#0F6E5F` / dark `#3CC2A6` — primary buttons, focus ring, active nav. `saffron` `#D9731A` — brand mark, sensitive-permission markers, highlights |
| Status | `success`, `warning`, `danger`, `info`, each with a `-soft` background |
| Radius | 6 / 8 / 12 / 16 px |
| Elevation | `shadow-card` (resting), `shadow-pop` (menus, dialogs) |
| Motion | `ease-out-soft` cubic-bezier(.22,1,.36,1), 150–200 ms; disabled under `prefers-reduced-motion` |

Components only reference semantic tokens (`bg-surface`, `text-ink-muted`) — never hex values — so light/dark and future company branding work by swapping variables.

## Type scale

| Use | Size / weight |
|---|---|
| Page title | 26 / 600, tracking −0.02em |
| Section heading | 17 / 500 |
| Card title | 15 / 600 |
| Body | 14 / 400 |
| Secondary, table cells | 13 / 400 |
| Labels, overlines | 11 / 500, uppercase, tracking +0.05em |
| Data / identifiers | JetBrains Mono 12.5–13 |

## Components (Phase 1)

`Button` (primary · secondary · ghost · danger; sm · md · icon; loading), `Card` family, `Badge` (7 tones), `StatusDot`, `Input` (invalid state), `Kbd`, `AppShell` (collapsible sidebar ⌘\\, mobile drawer, top bar with search, language and theme), `CommandPalette`.

Upcoming with the phases that need them: DataTable (TanStack Table: column ordering, saved views, inline edit, bulk actions), Dialog/Sheet, Tabs, Combobox, DatePicker, Toast, Kanban board, Timeline/Gantt, Charts (ECharts theme from these tokens), Workflow canvas (React Flow), drag-and-drop dashboard grid.

## Layout

* Sidebar 248 px (60 px collapsed), sticky top bar 56 px, content max-width 1152 px (dashboards can opt into full width).
* Breakpoints: Tailwind defaults; sidebar becomes a drawer below `md` (768 px).
* Company switcher (Phase 3) sits at the top of the sidebar, showing the active company's logo and brand colour.

## Accessibility

WCAG 2.1 AA: text contrast ≥ 4.5:1 in both themes, visible `:focus-visible` ring, colour never the only signal (badges carry text), dialogs are `aria-modal` with keyboard handling, `lang` attribute follows the selected locale.
