---
name: Patchouli
description: A calm, neutral desktop tracker for an AniList or MyAnimeList list, where poster art and data carry the colour.
colors:
  cobalt: "#2563eb"
  cobalt-deep: "#1d4ed8"
  cobalt-hover: "#1e40af"
  cobalt-pressed: "#1e3a8a"
  cobalt-wash: "rgb(37 99 235 / 0.10)"
  cobalt-edge: "rgb(37 99 235 / 0.30)"
  cobalt-dark: "#60a5fa"
  cobalt-deep-dark: "#2563eb"
  cobalt-hover-dark: "#1d4ed8"
  cobalt-pressed-dark: "#1e40af"
  cobalt-wash-dark: "rgb(96 165 250 / 0.14)"
  cobalt-edge-dark: "rgb(96 165 250 / 0.36)"
  on-cobalt: "#ffffff"
  washi-ground: "#f5f4f0"
  washi-panel: "#ffffff"
  washi-raised: "#f0eee9"
  washi-sunk: "#e6e3dc"
  washi-sidebar: "#eeece6"
  washi-rule: "#e2dfd8"
  washi-rule-strong: "#ccc8be"
  ink: "#161618"
  ink-soft: "#3c3c43"
  ink-muted: "#5f5f68"
  ink-faint: "#9898a1"
  sumi-ground: "#101012"
  sumi-panel: "#17171a"
  sumi-raised: "#1e1e23"
  sumi-sunk: "#27272e"
  sumi-sidebar: "#131316"
  sumi-rule: "#25252c"
  sumi-rule-strong: "#363640"
  chalk: "#f3f3f5"
  chalk-soft: "#c8c8d0"
  chalk-muted: "#8c8c98"
  chalk-faint: "#5e5e69"
  signal-red: "#dc2646"
  signal-red-dark: "#fb7185"
  signal-green: "#047857"
  signal-green-dark: "#34d399"
  signal-amber: "#a15c07"
  signal-amber-dark: "#f59e0b"
  score-gold: "#c27803"
  score-gold-dark: "#fbbf24"
typography:
  display:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "24px"
    fontWeight: 700
    lineHeight: 1.25
    letterSpacing: "-0.015em"
  title:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 600
    lineHeight: 1.3
  subhead:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 600
    lineHeight: 1.35
  body:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.45
  caption:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
  micro:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "11px"
    fontWeight: 600
    lineHeight: 1.2
    letterSpacing: "0.05em"
  mono:
    fontFamily: "Cascadia Mono, JetBrains Mono, Consolas, monospace"
    fontSize: "12px"
rounded:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  pill: "999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
  xxl: "32px"
  xxxl: "48px"
icons:
  style: "1.75px rounded-stroke geometric outline on 24x24 grid"
  sm: "12px"
  md: "16px"
  lg: "20px"
components:
  button:
    backgroundColor: "{colors.washi-panel}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "4px 12px"
    height: "30px"
  button-hover:
    backgroundColor: "{colors.washi-raised}"
  button-primary:
    backgroundColor: "{colors.cobalt-deep}"
    textColor: "{colors.on-cobalt}"
    rounded: "{rounded.sm}"
    padding: "4px 12px"
    height: "30px"
  button-primary-hover:
    backgroundColor: "color-mix(in srgb, #1d4ed8 85%, #000)"
  button-ghost:
    textColor: "{colors.ink-muted}"
    rounded: "{rounded.sm}"
    padding: "4px 12px"
  input:
    backgroundColor: "{colors.washi-panel}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "4px 9px"
    height: "30px"
  nav-item:
    textColor: "{colors.ink-soft}"
    rounded: "{rounded.sm}"
    padding: "0 10px"
    height: "33px"
  nav-item-hover:
    backgroundColor: "{colors.washi-raised}"
    textColor: "{colors.ink}"
  nav-item-active:
    backgroundColor: "{colors.washi-panel}"
    textColor: "{colors.ink}"
  nav-count:
    backgroundColor: "{colors.washi-sunk}"
    textColor: "{colors.ink-muted}"
    rounded: "{rounded.pill}"
    padding: "1px 6px"
  nav-count-active:
    backgroundColor: "{colors.cobalt-wash}"
    textColor: "{colors.cobalt}"
  badge:
    backgroundColor: "{colors.washi-raised}"
    textColor: "{colors.ink-muted}"
    rounded: "5px"
    padding: "0 6px"
  badge-accent:
    backgroundColor: "{colors.cobalt-wash}"
    textColor: "{colors.cobalt}"
  chip:
    backgroundColor: "{colors.washi-raised}"
    rounded: "{rounded.sm}"
    padding: "2px 10px"
  card-continue:
    backgroundColor: "{colors.washi-panel}"
    rounded: "{rounded.md}"
    padding: "10px"
  panel:
    backgroundColor: "{colors.washi-panel}"
    rounded: "{rounded.lg}"
    padding: "16px"
  segmented-active:
    backgroundColor: "{colors.washi-panel}"
    textColor: "{colors.ink}"
    rounded: "{rounded.xs}"
    padding: "2px 8px"
    height: "24px"
---

# Design System: Patchouli

## Overview

**Creative North Star: "Sumi & Washi"**

Patchouli is a quiet desktop instrument made of two materials: Washi, a warm paper ground (#f5f4f0) with white panels and warm grey rules, and Sumi, a true-neutral charcoal (#101012) with no tint at all. The chrome stays out of the way so the things that matter, poster art, episode counts, sync state, carry the colour. One cobalt accent marks where you are and what you can do; everything else is ink on paper or chalk on ink.

The density is that of a working tool opened for a quick check-in: a 13.5px base size, 30px controls, a 224px sidebar, a 32px status bar, and a virtualised table that can hold hundreds of rows. Panels are flat, white (or charcoal) cards lifted from the ground by a single soft card shadow; selection is shown by a white tile with a small shadow step, a cobalt icon, or a cobalt wash, never by heavier decoration. Hover feedback is instant: surfaces change tone without transitions.

The world refuses the category's tinted-dark streaming look and the violet-tinted world it replaced. No gradients, no glass or blur, no glows; system fonts only.

**Key Characteristics:**
- Two neutral materials: warm Washi paper in light, untinted Sumi charcoal in dark.
- One cobalt accent for place, selection and the primary action.
- Flat panels on a three-step shadow vocabulary (pressed-in, resting, floating).
- 7px control corners, 10px cards, 14px panels, pill count chips.
- Tabular figures wherever numbers sit in columns.
- Status colour (green, amber, red) appears only as signal: the sync dot, on-disk progress, the Now playing border.

## Colors

A neutral paper-and-ink palette in two themes, with a single cobalt accent and a small set of signal colours.

### Primary
- **Cobalt** (`cobalt` light, `cobalt-dark` dark): the accent. Active nav icon, focus ring, selected tab underline, progress fill, sort marks, today in the calendar, links, heatmap top level.
- **Deep Cobalt** (`cobalt-deep`, `cobalt-deep-dark`): the filled primary button and the brand mark; the button darkens on hover (Deep Cobalt mixed 85% with black) so white text keeps its contrast in both themes.
- **Cobalt Wash** and **Cobalt Edge** (`cobalt-wash`, `cobalt-edge` and dark twins): selected table rows, active nav-count chips, the accent badge, callouts, menu hover, calendar chips, and the playing state's border on Now playing.
- *Open decision:* the accent hue itself is not settled (a standalone mock also tries vermilion and jade). Cobalt is the shipped accent and stands until the user chooses; any replacement swaps the whole `--accent` family and keeps the One Cobalt Rule's role.

### Neutral
- **Washi Ground** / **Sumi Ground**: the app background behind pages.
- **Washi Panel** / **Sumi Panel**: cards, tables, the Inspector, inputs, buttons, dialogs.
- **Washi Raised** / **Sumi Raised**: hover fills, table headers, chips, poster placeholders.
- **Washi Sunk** / **Sumi Sunk**: progress tracks and resting count chips.
- **Washi Sidebar** / **Sumi Sidebar**: the sidebar and the status bar, one step off the ground.
- **Ink** / **Chalk** (text), **Ink Soft** / **Chalk Soft** (nav labels, synopsis), **Ink Muted** / **Chalk Muted** (secondary text, labels, column headers, sidebar group labels), **Ink Faint** / **Chalk Faint** (non-text marks only: the logged-out status dot and the airing-unknown colour).
- **Washi Rule** / **Sumi Rule** and the Strong variants: 1px borders on every panel and between rows; Strong for hover borders and floating surfaces.

### Signal
- **Signal Green**: connected sync dot, episodes on disk, airing now, success messages.
- **Signal Amber**: unsent changes on the sync dot, the unrecognised Now playing border, not-yet-aired, warning badges.
- **Signal Red**: sync errors, invalid inputs, destructive menu items.
- **Score Gold**: score display only.

### Named Rules
**The Poster Carries the Colour Rule.** Chrome is neutral. Colour on screen comes from poster art, the one accent, and signals; never tint a surface or a text colour toward a hue.

**The One Cobalt Rule.** Cobalt marks the current place, the current selection, or the primary action. If it is not one of those, it is not cobalt.

**The Signal Only Rule.** Green, amber and red say something about state (synced, queued, failed, on disk, airing). They are never decoration.

## Typography

**Body Font:** Segoe UI Variable Text (with Segoe UI, system-ui, sans-serif)
**Label/Mono Font:** Cascadia Mono (with JetBrains Mono, Consolas, monospace) for paths and code

**Character:** One Windows system family at a compact 13.5px base, weighted rather than sized for hierarchy. No web fonts.

### Hierarchy
A strict 6-step integer scale (zero fractional pixel sizes for crisp DirectWrite/ClearType rendering):
- **Display** (700, 24px, lh 1.25, -0.015em): page titles (`h1`) and profile stat figures (tabular).
- **Title** (600, 18px, lh 1.3): section headings (`h2`), dialog titles, and Now Playing active title.
- **Subhead** (600, 14px, lh 1.35): card titles, Inspector title, `h3`, brand wordmark, active nav items.
- **Body** (400, 14px, lh 1.45): default application text, inputs, buttons, menu items.
- **Caption** (400, 12px, lh 1.4): meta lines, status bar, secondary table columns, hints, tooltips.
- **Micro** (600, 11px, lh 1.2, 0.05em, uppercase): table column headers, Inspector field labels, sidebar group labels, badges, count pills.

### Named Rules
**The Tabular Figures Rule.** Any number that can sit above another (counts, scores, progress, stats, times) uses `font-variant-numeric: tabular-nums`.

**The Functional Caps Rule.** Small uppercase labels name a column, a field or a group of controls. They never sit above a headline as decoration.

## Layout

A fixed desktop shell: a grid of a 224px sidebar and a fluid content column over a full-width 32px status bar. The sidebar stacks the brand row (mark, wordmark, theme toggle), grouped nav items with count chips, a spacer, then the account chip and settings button divided by a rule. Pages scroll inside the content column with 20px vertical and 28px horizontal padding; a page header (34px min) holds the h1 and right-aligned actions 18px above content.

Rhythm runs strictly on the 4/8pt scale: `4 / 8 / 12 / 16 / 24 / 32 / 48px`. Zero arbitrary values. Controls and chips sit 8px apart, cards in a grid 12px apart, panels and split views 16px apart, page padding is 24px, and modal insets are 32px. Home lays Continue watching cards on an auto-fill grid. The Anime List is a split view: the table flexes, and a 296px Inspector panel sits 16px to its right for inline edits.

Narrow windows (800px minimum):
- With the Inspector open (1021px and up) the table keeps only title, progress, score, type and season; Started, Completed and Updated are hidden. Between 1021 and 1180px it hides Season as well.
- Under 1180px, without the Inspector, the list table drops its Started and Completed columns.
- Under 1020px the Inspector and its toggle are hidden.
- Under 900px the sidebar collapses to a 56px icon rail (labels, wordmark, group labels and account text hidden), the table drops Season and Updated too, and Settings and dialog details stack to one column.

## Elevation & Depth

A hybrid of tonal layering and three soft shadows. The ground is the lowest plane; the sidebar and status bar sit one tone off it; panels and cards are white (or charcoal) and carry a soft resting shadow. Shadows are diffuse and neutral, never coloured, never hard-edged. Dark theme deepens each shadow rather than adding light.

### Shadow Vocabulary
- **Pressed-in** (`--shadow-sm`, `0 1px 2px rgb(0 0 0 / 0.05)`; dark `0.3`): the selected state of nav items, the account chip, settings button and segmented control: a white tile lifted barely off the sidebar.
- **Resting** (`--shadow-card`, `0 2px 10px rgb(20 18 14 / 0.05), 0 1px 2px rgb(20 18 14 / 0.04)`): Now playing, Continue cards, the list table, the Inspector, season tiles, stat tiles and profile panels.
- **Floating** (`--shadow`, `0 20px 50px rgb(15 14 12 / 0.18), 0 4px 12px rgb(15 14 12 / 0.08)`): context menus, dialogs, the command palette, toasts.

### Named Rules
**The Three-Step Lift Rule.** Only three shadows exist: pressed-in for a selected tile, resting for a panel, floating for anything above the page. Do not invent a fourth.

**The No-Glow Rule.** Depth comes from tone and soft neutral shadow. No gradients, glass, blur or coloured glows.

## Shapes

Gently rounded rectangles on a strict 4pt radius scale: `4px` (`xs`) for inner pieces (badges, checkboxes, segmented inner tiles, menu items, progress bars), `8px` (`sm`) for controls (buttons, inputs, selects, nav items, posters, notices, toasts), `12px` (`md`) for cards, panels, tables and popups, `16px` (`lg`) for dialogs and the command palette, and `999px` (`pill`) for avatars, status dots and count pills. Every panel has a 1px rule border and resting shadow. Selected table rows keep a 2px cobalt left edge inside their wash.

## Components

### Buttons
Compact and quiet: the default button is a white tile, and only the primary action is filled.
- **Shape:** gently rounded (7px), 30px tall, 4px 12px padding, 500 weight.
- **Default:** panel fill, 1px rule border, ink text. Hover moves to the raised fill and the strong rule.
- **Primary:** Deep Cobalt fill and border with white text; hover darkens it (85% Deep Cobalt mixed with black).
- **Ghost / icon:** transparent with muted text; hover shows the raised fill.
- **Link:** inline cobalt underlined text, no box.
- **Mini (status bar):** 22px, 4px corners, cobalt wash and edge with cobalt text; hover fills Deep Cobalt.
- **Focus:** a 2px cobalt outline 2px out on every focusable element.
- **Disabled:** 45% opacity.

### Chips and Badges
- **Nav count:** a pill (1px 6px, 11px/600 tabular) in the sunk fill with muted text; on the active item it turns cobalt wash with cobalt text.
- **Badge:** 5px corners, 11px/600, raised fill and rule border; accent, ok (green wash) and warn (amber wash) variants.
- **Chip:** 7px corners, 12px, raised fill, rule border.

### Cards / Containers
- **Corner Style:** 10px for cards, 14px for panels.
- **Background:** panel fill on the ground.
- **Shadow Strategy:** resting shadow (see Elevation).
- **Border:** 1px rule; hover takes the strong rule and the raised fill.
- **Internal Padding:** 10px for Continue cards, 16px for the Inspector, 16px 20px for Now playing.

### Inputs / Fields
- **Style:** panel fill, 1px rule border, 7px corners, 30px tall, 4px 9px padding.
- **Hover:** strong rule border.
- **Focus:** the global 2px cobalt outline.
- **Error:** Signal Red border via `aria-invalid`.

### Navigation
- **Sidebar items:** 33px, 7px corners, ink-soft text at 500 with muted icons. Hover takes the raised fill. Active becomes a white tile with a rule border, the pressed-in shadow, 600 weight and a cobalt icon; no side stripe. The account chip and settings button use the same active tile.
- **Tabs:** muted text with a 2px underline that turns cobalt when selected; tab counts take the cobalt wash when selected.
- **Segmented control:** a raised track with 2px padding; the pressed option is a white 4px tile with the pressed-in shadow.
- Under 900px the sidebar becomes an icon rail.

### Now Playing
The state is carried by the border alone: cobalt edge while playing, plain rule when idle, amber when the title is not recognised. 14px panel, resting shadow, a 44px circular icon well on the left, the 16px/600 title, and an inline confirm strip in cobalt wash for the countdown.

### Continue Watching Card
A horizontal 10px card: a 58px poster on the left, a two-line clamped title with an episode and time meta line, an optional green "on disk" line, and a foot row of a 4px progress bar (cobalt watched over a 45% green on-disk layer) with a 24px + button to mark the next episode. The whole card opens the entry; Enter and Space work on it.

### List Table and Inspector
A 14px panel holding a sticky uppercase header in the raised fill and fixed-height virtualised rows divided by 1px rules. Hover takes the raised fill; the selected row takes the cobalt wash with a 2px inset cobalt bar, and reveals the episode step buttons. The Inspector is a 296px panel with a poster head, uppercase field labels and a full-width primary action at the bottom.

### Status Bar
32px, sidebar tone, 12px muted text. A 7px sync dot leads: green connected, amber unsent changes, red error, faint when logged out; the sync icon spins (1.2s linear) while syncing. What's playing sits at the right.

## Do's and Don'ts

### Do:
- **Do** keep surfaces neutral: Washi ground, panel and rule in light; untinted Sumi charcoal in dark.
- **Do** reserve cobalt for the current place, the selection, the primary action, focus and progress.
- **Do** use only the three shadows: pressed-in for a selected tile, resting for panels, floating for overlays.
- **Do** use 7px corners on controls, 10px on cards, 14px on panels, and pills only for nav counts.
- **Do** set every column of numbers in tabular figures.
- **Do** show an active nav item, account chip or settings button as a white tile with a rule border, the pressed-in shadow and a cobalt icon.
- **Do** carry state through signal colour on a small mark (the sync dot, a border, a progress layer), not through filled surfaces.
- **Do** ship both themes for every new surface and keep the 2px cobalt focus outline visible.
- **Do** use system fonts only (Segoe UI Variable Text, Cascadia Mono).

### Don't:
- **Don't** use gradients, glass, backdrop blur or coloured glows.
- **Don't** tint the neutral surfaces or the dark theme toward violet, blue or any hue.
- **Don't** add a fourth shadow or a hard offset shadow.
- **Don't** use green, amber or red decoratively.
- **Don't** mark active navigation or chips with a coloured side stripe.
- **Don't** set text in Ink Faint or Chalk Faint; use Muted for the quietest text.
- **Don't** place small uppercase labels above headlines as decoration; they name columns, fields and groups only.
- **Don't** load web fonts.
