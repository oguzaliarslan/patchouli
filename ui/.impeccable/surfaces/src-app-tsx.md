---
version: 1
slug: "src-app-tsx"
primary_target: "src/App.tsx"
related_targets: ["src/styles.css"]
---

# App shell (all pages)

Scope: the whole desktop app UI under `ui/src` (shell, sidebar, status bar and every page). Visitor mode: Operate.

Audience and job: AniList/MyAnimeList list keepers opening a tray app for a quick check-in: what's playing, what's next, fix an entry, then leave. Constraints live in PRODUCT.md.

Chosen direction: "Sumi & Washi", pinned by the user, who built it themselves on this branch and confirmed it ("Yes, go with it") over the rolled hand.

Unresolved: the accent. The app ships cobalt blue; `ui-sample/index.html` defaults to vermilion with cobalt and jade presets. Cobalt stands until the user decides.

## Direction contract

THESIS: A calm, neutral desktop tool that lets poster art and data carry the colour. It refuses the category's tinted-dark streaming look and the old violet-tinted world.

OWN-WORLD: Washi light (warm paper #f5f4f0 ground, white panels, warm grey rules) and Sumi dark (true-neutral charcoal #101012). One cobalt accent. Flat panels, a small shadow step, 7px control corners, pill count chips, a coloured sync dot.

STORY: The visitor sees what's playing and what to watch next, bumps an episode from Home, edits an entry inline from the List inspector without opening a dialog, and switches theme from the sidebar.

FIRST VIEWPORT: 224px sidebar (brand and theme toggle at top, nav groups, account chip and settings at the bottom); page header with actions; Home's Now playing card over a Continue watching grid whose cards end in a progress bar and a + button; 32px status bar with the sync dot left and the playing item right.

FORM: user-built incumbent refinement. seed: none (pinned): "Yes, go with it" (treat Sumi & Washi as the chosen world).

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
