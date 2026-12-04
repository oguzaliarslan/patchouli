# Product

<!-- impeccable:product-schema 1 -->

## Platform

desktop

A native Rust desktop app on Windows, with an [Iced](https://iced.rs) UI. Only Windows has been tested. The design language is the app's own, not native Windows controls.

## Users

Anyone who keeps an anime list on AniList or MyAnimeList and watches episodes on their PC. People moving off Taiga are one group among them, not the main audience. Lists often run to hundreds of entries.

The app usually runs in the background in the system tray. People open it to check what they're watching, fix a list entry, see what airs next or grab new episodes, then leave.

## Product Purpose

Patchouli keeps an AniList or MyAnimeList list up to date without manual bookkeeping. It notices the episode playing in a media player (mpv, VLC, MPC-HC and most others) or a browser, recognises the anime from the file name, and after a short countdown marks the episode as watched.

Around that it offers a full list manager (status, progress, score, dates, rewatching, notes), search, a season browser, a sequels view, an airing schedule, watch history, the user's local video folders, and torrent feeds that pick out new episodes of followed shows.

Success means the list is right without the user having thought about it, and the app answers "what do I watch next?" at a glance.

## Positioning

Automatic detection from local players and browsers, tied to the user's real AniList or MyAnimeList list. Most list sites and apps need the episode logged by hand.

Patchouli began as a Rust rewrite of Taiga (originally using Tauri, now native Iced) and can import a Taiga list, history and settings. It is now its own product: Taiga parity is not a goal, and Taiga's choices are evidence, not rules.

## Operating Context

- A desktop window: 1200 × 780 by default, 800 × 500 minimum, resizable, no mobile layout.
- Syncs with AniList or MyAnimeList. Changes made offline are queued and sent later.
- Detection polls running players. A "Now playing" card shows the recognised anime and episode, with a countdown and Update now / Cancel.
- Light and dark themes, following Windows or chosen in Settings.
- A status bar at the bottom shows account and sync state on the left and what's playing on the right.
- A dev build with a `portable` marker next to the executable runs on its own data folder (see docs/development.md).

## Capabilities and Constraints

- Pages: Home, Anime List, Schedule, History, Search, Seasons, Sequels, Library, Torrents, Profile, Compare lists, Settings.
- Long lists (500+ rows) use a virtualised table with fixed row heights. A dense table view must remain an option.
- Posters come from AniList or MyAnimeList at about 2:3 and are often missing; a placeholder with the title's first letter stands in.
- Titles show in romaji, English or Japanese, as the user chooses. They can be long and must truncate gracefully.
- Scores display in the user's service format: 1–10, 1–100, decimals, 5 stars or 3 faces.
- Airing data only gives the next episode's time; anything else on the Schedule is estimated and marked as such.
- Colours, spacing and radii are tokens in `app/src/ui/theme.rs`.
- States that must be handled: not logged in, empty list, loading, offline or sync error (including "login expired"), unsynced changes, nothing playing versus playing but not recognised, long titles, missing posters, unknown episode counts.
- Packaging uses `cargo-packager` (NSIS, MSI, custom Iced setup window, and portable ZIP) with signed GitHub Releases auto-updates (no public GitHub release has been published yet).

## Brand Commitments

- The name **Patchouli** is fixed.
- The app icon (`app/icons/`) and the tone of UI text are not binding.

## Evidence on Hand

- `docs/ui-brief.md` describes the pages, components and states. `ui-reference/` holds an earlier visual mock-up.
- No users, testimonials, download counts or press exist. Do not invent any.

## Product Principles

1. **The list stays right by itself.** Detection, sync and the offline queue matter more than any screen; never make the user do bookkeeping the app could do.
2. **Built for the daily check-in.** Opening the app should answer "what's next?" in a glance, then get out of the way.
3. **Dense when the list is long.** Hundreds of entries are normal; scanability and speed outrank decoration.
4. **Honest data.** Show what the service reported, and label estimates, queued changes and unknowns clearly.
5. **Our own product.** Taiga is the heritage, not the spec; better behaviour wins.

## Accessibility & Inclusion

- Full keyboard use with a visible focus ring.
- Usable with a screen reader.
- Sufficient text and control contrast in both light and dark themes.
