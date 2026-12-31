# Taiga → Rust + Iced Migration Plan

Source analysed: <https://github.com/erengy/taiga> (cloned 2026-11-17).

> Note: Patchouli originally prototyped its UI in Tauri + React, then moved to a native [Iced](https://iced.rs) desktop UI (`app/src/ui/`) packaged with `cargo-packager` and a custom Iced setup wrapper (`setup/`).

> This is the record of the port, not a description of the app today. Removed since: Discord and webhook sharing, the custom proxy, and most of the settings listed below.

---

## 1. What Taiga is

A Windows desktop app that **detects anime videos playing in local media players or browsers**, works out which anime and episode they are, and **updates the user's list on AniList, Kitsu or MyAnimeList**. It also keeps a local library and history, can search and browse anime, and shares "now watching" through Discord Rich Presence and a webhook.

### Branches and which one to port

| Branch | State | Stack | Use for the port |
|---|---|---|---|
| `master` (v1.4.1, Mar 2024) | Released, maintenance only | Win32/C++17, custom UI toolkit, XML files | Reference for features v2 doesn't have yet (torrents/RSS, seasons, stats) |
| `develop` (v2.0.0, active, last commit Nov 2026) | Rewrite in progress | **C++23 + Qt6** (Widgets, Network, Sql), SQLite | **Primary source.** It's cleaner and modular, and maps almost 1:1 onto a Rust workspace |

`develop` also has `src/v1/` (about 34.6k LOC). It's the old code kept for reference and isn't compiled. The live v2 code is about 41k LOC, and roughly half of that is Qt GUI.

---

## 2. Architecture of v2 (`develop/src`)

```
main.cpp ─► taiga::Application (QApplication)
              ├─ single-instance (QSharedMemory + QLocalServer)
              ├─ settings / accounts / session (QSettings INI files)
              ├─ anime::db, anime::history  (SQLite)
              ├─ sync::queue                (SQLite-backed offline update queue)
              ├─ track::media::detection    (polls players via Anisthesia, every 3s)
              ├─ track::updateSession       (countdown → commit state machine)
              ├─ share::discord::presence, share::http::webhook
              └─ gui::MainWindow (Home, Search, List, History, Library, Torrents*, Profile*)
```

### Modules

| Module | Files | Responsibility | Notes for the port |
|---|---|---|---|
| `base/` | chrono, file, log, settings, string, xml, rss | Utilities, `FuzzyDate`, INI settings wrapper | Replaced by std plus crates (`chrono`/`time`, `tracing`, `serde`) |
| `media/` | anime, anime_list, anime_db, anime_history, anime_season, anime_list_export, anime_utils | Domain model and SQLite persistence | Port the domain types straight across. Keep the **SQL schema** (`resources/sql/*.sql`) |
| `sync/` | service, queue, search_params, `anilist/`, `kitsu/`, `myanimelist/` | Service abstraction, three API clients, offline queue with retry and reconcile | Becomes an async `trait SyncService`. Queue logic: dirty-field bitflags, retry count, `pending_delete` |
| `track/` | episode, media, media_player, recognition*, scanner, play, update_* | Detection polling, filename parsing (Anitomy), title normalisation, title→ID cache, episode redirection (anime-relations), library-folder scan, update decision and session | **The core value of the app.** Port it carefully, test-first |
| `share/` | discord, discord_ipc, discord_rpc, event, http | Discord IPC over a local named pipe; JSON webhook (`version:1` schema) | Small and self-contained |
| `compat/` | anime, list, history, settings, common | Import v1 XML data (db, list, history, queue, settings) | Needed only if users migrate from Taiga v1. Use `quick-xml` |
| `taiga/` | application, settings, accounts, session, network, path, version, orange | App bootstrap, typed settings keys, credentials, proxy, portable data path | `orange` is a background thread (Easter egg, can be skipped) |
| `gui/` | main, common, models, settings, media, search, list, history, library, utils | Qt Widgets UI: list/table/card views, poster loading, tray, theming, 9 settings pages | **Rewritten** as a native Iced UI (`app/src/ui/`) |
| `resources/` | sql, gql (8 AniList queries), icons (SVG), styles, translations | Static assets | `.gql` and `.sql` files copy over verbatim. Icons are reusable. Translations need conversion |

### External dependencies (git submodules)

| Dep | License | Role | Rust strategy |
|---|---|---|---|
| **anitomy** | MPL-2.0 | Anime filename parser (header-only C++, about 1.5k LOC). Has `test/data.json` | **Port to a Rust crate** and use `data.json` as the parity test suite. Existing Rust crates (`anitomy-rs`) port the old v1 algorithm, so check them against `data.json` before adopting one |
| **anisthesia** | MIT | Media-player detection (Windows: window enumeration, open-file handles via `NtQuerySystemInformation`, UI Automation for browser tabs, Matroska title reading) + `players.anisthesia` data file (56 players) | **Port to Rust** using the `windows` crate. Reuse the data file as-is (public domain) |
| **anime-relations** | Public domain | Episode redirection rules (`MAL\|Kitsu\|AniList:range -> …`) | Bundle the `.txt` and write a parser (about 100 LOC). Support remote refresh |
| nstd, semaver | MIT | Small std helpers, semver | `semver` crate |
| utf8proc | MIT | Unicode normalisation | `unicode-normalization`, `caseless`, `deunicode` |

### Data model (SQLite, from `resources/sql`)

`anime`, `anime_list` (with `pending_delete`), `anime_settings` (per-anime display title, folder, synonyms), `history` (anime_id, episode, time), `queue` (anime_id, dirty bitflags, time, retry_count, last_error), `meta`.

Settings, accounts and session state are **INI files** through `QSettings`. Keys are listed in `taiga/settings.hpp` (for example `track.update.delay`, `sync.service`, `sharing.webhook.url`).

### Detection → update flow (the critical path)

```
poll (3s) ─► anisthesia: enumerate windows → match player → strategy
             (window_title regex | open_files | ui_automation)
          ─► file/title string
          ─► anitomy::parse → Episode{title, episode range, season, ext…}
             (fall back to parent directory names for the title/season)
          ─► normalize(title)  (unicode, punctuation, roman/ordinal/season numbers, transliteration)
          ─► cache lookup  normalized title → {anime_id: weight}
          ─► validate episode type/number; anime-relations redirect if out of range
          ─► UpdateDecision {Allow | Confirm | Deny} + Reason
          ─► UpdateSession phases: Idle → Countdown/WaitingForClose → Confirming → Committed/Cancelled
             (pauses when the player loses focus, trigger = AfterDelay | OnPlayerClose)
          ─► write list entry + history → sync::queue.push(id, dirty) → service API
          ─► share: Discord presence + webhook events (playing/stopped/updated)
```

### Auth flows today

| Service | Flow | Port consideration |
|---|---|---|
| AniList | Implicit grant. The user opens the browser and pastes the token back | Register **our own** client. Use a local loopback callback (`http://localhost:47312/callback/anilist`) so nobody has to paste |
| MyAnimeList | OAuth2 auth code + PKCE. Redirect to `taiga.moe/api/myanimelist/auth`, then paste the code | Taiga's redirect URL and client ID **cannot be reused**. Register our own app with a loopback (`http://localhost:47312/callback/myanimelist`) redirect |
| Kitsu | Password grant with a public client id and secret, plus refresh token | Same flow is OK. Store tokens in the **OS keychain** (`keyring` crate), not INI |

---

## 3. Key decisions and constraints

1. **License: Taiga is GPL-3.0.** A port that translates its code is a derivative work, so **our app must be GPL-3.0** too. The alternative is a clean-room reimplementation from behaviour and specs, which is slower and riskier. Anitomy (MPL-2.0) and Anisthesia (MIT) are permissive. **This has to be decided before any code is written.**
2. **Hardcoded client IDs and secrets** in Taiga belong to the Taiga project. We register our own apps with AniList, MAL and Kitsu.
3. **Platform scope.** Taiga is Windows-only (detection uses Win32 APIs). Rust and Iced run cross-platform, so we put detection behind a trait and **ship Windows first**. macOS and Linux get a stub detector at first, which later can use MPRIS on Linux and AppleScript/Accessibility on macOS.
4. **Port v2 (`develop`) semantics, not v1.** Features that exist only in v1 (torrents/RSS feeds, seasons browser, stats, mIRC/Twitter sharing, auto-updater) go in a later phase.
5. **Keep the SQLite schema compatible** so a v2 Taiga database can be imported directly.

---

## 4. Target architecture

### Stack

- **Shell & UI:** Native Rust desktop UI with `iced` (0.14), `tray-icon`, `global-hotkey`, `auto-launch`, `rfd`, `notify-rust`, `open`, `minisign-verify`
- **Packaging & Setup:** `cargo-packager` (NSIS & WiX MSI installers) plus a custom Iced setup window (`setup/`)
- **Backend:** Rust 2024 edition, `tokio`, `reqwest` (native-tls/Schannel, proxy support), `rusqlite` (bundled) + hand-rolled migrations, `serde`, `log`, `keyring`, `windows` crate, `quick-xml`, `regex`, `bitflags`, `chrono`

### Cargo workspace layout

```
patchouli/
├─ Cargo.toml                  # workspace
├─ crates/
│  ├─ core/                    # domain: Anime, ListEntry, Status, Type, FuzzyDate, Fields bitflags, Season
│  ├─ db/                      # rusqlite connection, migrations (from resources/sql), repos: anime, list, history, queue, meta
│  ├─ settings/                # typed settings store (settings.json) with change notifications
│  ├─ anitomy/                 # Rust port of anitomy + data.json parity tests
│  ├─ detect/                  # trait MediaDetector; windows impl (anisthesia port), linux/macos impls, players.anisthesia parser
│  ├─ recognition/             # normalize, title cache, relations, validate, identify, path parsing, scanner
│  ├─ track/                   # UpdateDecision + UpdateSession state machine (pure, clock-injected)
│  ├─ sync/                    # Client; anilist (GraphQL), myanimelist (REST v2); queue
│  ├─ share/                   # discord IPC client (named pipe / unix socket), webhook
│  ├─ feed/                    # RSS torrent feeds, filter engine, magnet/.torrent downloads
│  └─ compat/                  # Taiga v1 XML + Taiga v2 SQLite/JSON importers
├─ app/                        # main desktop app crate: AppState, host/events, commands, updater, tray, Iced UI (`app/src/ui/`)
│  ├─ resources/               # players.anisthesia, anime-relations.txt
│  └─ icons/                   # app icons
└─ setup/                      # custom Iced Windows setup window embedding the NSIS installer
```

Each crate apart from `detect` (Windows parts), `app`, and `setup` is **pure and unit-testable without a GUI**.

### Runtime model

- `AppState` (managed by `AppHandle` in `app/src/host.rs`) holds `Db`, `Settings` (`RwLock` + change notifications), `SyncManager`, `Detector`, `UpdateSession`, `ShareHub`, `Updates`.
- Background `tokio` tasks:
  - **detector loop** (interval from settings, 3s by default) → `mpsc` → **update session task** (1s tick)
  - **sync queue worker** (processes on push, plus periodic retry with backoff)
  - **share task** (subscribes to episode and update-state broadcasts)
- Backend → UI: `AppHandle::emit(Event)` over a `tokio::sync::mpsc` channel subscribed to by the Iced UI (`SettingsChanged`, `Sync`, `LibraryAvailable`, `DiscoverChanged`, `Torrents`, `Tracking`, `UpdateAvailable`, `UpdateProgress`, `ShowWindow`, `Quit`).
- UI → backend: direct async Rust calls into `app/src/commands.rs` (list, anime, search, history, settings, auth, sync, tracking, library, torrents, import, updates).
- Images: fetch and cache posters on disk in `app/src/posters.rs` using the shared HTTP client (proxy applies) and load them into Iced image handles.

### C++ → Rust mapping

| C++ (Qt) | Rust |
|---|---|
| `QObject` signals/slots | `tokio::sync::{broadcast, watch, mpsc}` + `AppHandle` `Event` stream |
| `QTimer` | `tokio::time::interval` |
| `QRestAccessManager` / `QNetworkRequestFactory` | `reqwest::Client` (`patchouli_sync::http`) with auth, retry and token refresh |
| `QSqlDatabase` / `QSqlQuery` | `rusqlite` + `spawn_blocking` |
| `QSettings` INI | `serde` JSON settings file (`crates/settings`) + `keyring` for secrets |
| `Q_DECLARE_FLAGS(Fields)` | `bitflags!` |
| `QSharedMemory` + `QLocalServer` single instance | Local single-instance lock (`app/src/instance.rs`) |
| `QSystemTrayIcon` | `tray-icon` crate |
| `QLocalSocket` (Discord) | `tokio::net::windows::named_pipe` / `UnixStream` |
| `QXmlStreamReader` (compat) | `quick-xml` |
| Qt Linguist `.ts` | Deferred until translations are needed |

---

## 5. Phased plan

Estimates assume one experienced Rust developer. With a dedicated frontend developer, phases 3 and 6 can run in parallel with phases 2, 4 and 5.

### Phase 0: Decisions and setup (about 1 week)
- [x] Decide on licensing: GPL-3.0 port (`LICENSE`)
- [x] Pick a product name: Patchouli
- [ ] Register OAuth apps on AniList and MyAnimeList, and a Discord application (needs the owner's accounts)
- [x] Scaffold: `cargo` workspace, native Iced UI + `cargo-packager`, CI (`.github/workflows/ci.yml`)
- [x] Vendor resources: `players.anisthesia`, `anime-relations.txt`, `gql/*.gql`; an original pixel-art leaf icon (`app/icons/`, generated by `scripts/gen_leaf.py`)
- **Exit:** an app window builds in CI and produces an installer artifact

### Phase 1: Core domain and storage (1–2 weeks) ✅
- [x] `core`: port `anime.hpp`, `anime_list.hpp`, `anime_settings.hpp`, `anime_season`, `FuzzyDate`, all enums with stable integer values (they're stored in the DB)
- [x] `db`: migrations from `create*.sql`, repositories for anime, list, settings, history, queue, meta. Fix the `anime_list` FK, which points at a non-existent `media` table
  - Migration 2 also re-keys `anime_list` by `media_id`: Taiga keys it by the service entry ID, which is 0 for every unsynced entry, so they overwrote each other
  - Foreign keys stay unenforced, as in Taiga (history and queue can refer to deleted anime)
- [x] Settings store with the same key namespace as `taiga/settings.hpp`, plus change notifications (`crates/settings`, Taiga's `settings.json` format, unknown keys preserved)
- [x] Data path: portable mode (a `portable` file next to the exe) vs `%APPDATA%`
- **Exit:** repository round-trip tests pass, and a sample DB loads (`crates/db/tests/taiga_v2.rs` builds a database the way Taiga writes it)

### Phase 2: Sync services (3–4 weeks), AniList and MyAnimeList ✅
- [x] Service client (`patchouli_sync::Client`, an enum rather than a trait object since the methods are async): user, fetch_anime, search, fetch_list, save/delete entry, anime_page_url
- [x] **AniList**: GraphQL with the existing `.gql` files, error mapping, duplicate entries from custom lists skipped. Rating-system display (`anilist_ratings`) is left to the phase 3 UI; scores are stored 0–100 and the account's score format is saved
- [x] **MyAnimeList**: REST v2, PKCE, refresh-on-401 (refreshed tokens saved), paged list fetch with pruning
- [ ] **Kitsu**: deferred
- [x] **Queue**: port of `sync/queue.cpp`, including dirty-field merge, `modifiedWhileProcessing`, reconcile with the remote entry, retry count and last error, 10 s debounce and 5 min retry. Fetching skips entries with unsent changes (Taiga could overwrite them)
- [x] Auth via a loopback server (`http://localhost:47312/callback/<service>`). Tokens in Windows Credential Manager, split into chunks because an entry holds at most 1280 characters
- [x] The local list belongs to one service (`meta.service`); logging in to the other asks before replacing it
- [x] Proxy support (`network.proxy.*`): one shared client (`patchouli_sync::http`) for syncing, logins, posters, the webhook, torrents, data-file refresh and the updater; HTTP or SOCKS5 with login, applied when settings change; without a host, the Windows proxy. Tested against a local proxy (`crates/sync/tests/proxy.rs`) and in the app
- **Exit:** integration tests against `wiremock` pass. Manual login and sync need registered client IDs (see README)

### Phase 3: UI foundation (3–4 weeks, can run in parallel) ✅
- [x] App shell: sidebar navigation (Home, Search, List, History, Library, Settings), status bar with sync state and errors, now-playing placeholder on Home
- [x] Anime list: virtualised table **and** card view, text and type filters, sorting (click for primary, Shift+click for secondary, persisted), status tabs with counts, context menu (`media_menu`: details, edit, watched episode, status, score, open page, copy, remove)
- [x] Anime detail dialog (`media_dialog`): details, list-entry editor (fuzzy dates, score in the account's format), per-anime settings (display title, folder, alternative titles)
- [x] Search page with filters (season, year, type, status); season browsing
- [x] History page, grouped by day
- [x] Settings: Application, Accounts, Library, Recognition, Media players (from `players.anisthesia`), Streaming, Sharing, Advanced
- [x] Theming: light/dark/system, NSFW hiding, title language (romaji/english/native)
- [x] Tray icon (show, sync, quit), close/start to tray, window position and size persistence
- [x] Portable dev mode (`portable` marker file next to the binary) for UI work without touching real user data
- [x] Poster disk cache (`app/src/posters.rs`): downloads images with the shared client (proxy applies) into `<data>/images/` and loads cached posters directly in Iced
- [ ] i18n (phase 6)
- **Exit:** a user can log in, see the synced list, edit entries and search, with no detection yet (verified against sample data; a real login needs client IDs)

### Phase 4: Recognition (2–3 weeks, test-driven) ✅
- [x] `anitomy` crate: port parser and options. It matches the C++ library element for element (kind, value, byte position) on all 275 golden cases: Anitomy's `test/data.json` inputs plus extra edge cases, with output recorded from the C++ build (`crates/anitomy/tests/oracle`). C++ quirks are kept for parity and commented
- [x] `recognition`: `normalize` (unicode NFKC, punctuation, ordinals, roman numerals, season numbers, transliteration), title index (titles + synonyms + user synonyms, with weights), `parse_parent_directories`, validate, `identify` with an explanation of each candidate
  - Deviation from Taiga v2: with a season above 1, `Title Season N` is looked up before the bare title, since Anitomy separates the season (Taiga v2 matches `Title S2 - 05` to season 1)
- [x] `relations`: parse `anime-relations.txt` (`~`, `?`, `!`, per-service column), lookup by service id; a copy in the data folder overrides the bundled file
- [x] Library scanner: `find_episode`, `find_folder`, `is_inside_library_folders` (`walkdir`), library scan, plus play next / random / specific episode and open folder
- [x] Golden corpus from the C++ build (for Anitomy; recognition is covered by unit tests, since the C++ recognizer needs Taiga's whole app)
- **Exit:** recognition tests pass, and a filename can be debugged from Settings › Recognition › Test a file name

### Phase 5: Media detection and auto-update (3–4 weeks, highest technical risk) ✅
- [x] `players.anisthesia` parser (tab-indented format, regexes start with `^`), same state machine and errors as Anisthesia
- [x] Windows detector (`crates/detect`, Anisthesia port with the `windows` crate):
  - window enumeration (`EnumWindows`, class name, process exe, the same filters)
  - `window_title` strategy (title formats as full-match regexes, first non-empty group)
  - `open_files` strategy (`NtQuerySystemInformation(SystemExtendedHandleInformation)` + `DuplicateHandle` + `GetFinalPathNameByHandle`), skipping handles that aren't read-only like Anisthesia does, so pipes that hang aren't touched. Detection runs on its own thread, so a slow poll never blocks the UI
  - `ui_automation` strategy for browsers (`IUIAutomation`, tree walk skipping documents)
  - Matroska title reading: not ported; Taiga v2 doesn't use it
- [x] `track`: `update_decision.cpp` and the `UpdateSession` state machine as **pure code driven by ticks**, with tests for focus pause, OnPlayerClose, closing too soon, dismissal, already-watched, skips-ahead, late identification
- [x] Commit path: list entry via `entry_with_episode_watched` → synchronizer (history + queue + events); OS notification for the Confirm phase
- [x] Disabled players, detection interval, streaming (browser) switch, `libraryOnly`, `pauseWhenUnfocused`
- [x] Verified on this machine: real mpv (open files + title) and Firefox (UI Automation) detected; end to end in the app with a fake MPC-HC (`crates/detect/examples/fake_player.rs`): episode 3 recorded after the 10 s delay, history added, change queued
- [ ] Manual check with VLC, PotPlayer and Chrome/Edge (needs those players and a logged-in account)
- **Exit:** watching a file updates the list end to end (done with the fake player; real players still to be tried by hand)

### Phase 6: Sharing and polish (1–2 weeks) ✅
- [x] Discord IPC client (`crates/share`): handshake, framing, ping/pong, reconnect with backoff (2 s doubling to 1 min), stop on invalid application ID, `SET_ACTIVITY` (port of `discord_rpc::toJson` with text trimming and up to 2 buttons). Tested against a fake Discord on a named pipe
  - Needs our own Discord application ID (`TRACKER_DISCORD_APP_ID`); Taiga's would show "Taiga" on profiles
- [x] Webhook: Taiga's v1 event schema (playing/stopped/updated, custom headers), 1.5 s debounce, private entries never shared. Verified end to end against a local listener
- [x] List export (`anime_list_export`): Markdown and MyAnimeList XML
- [ ] i18n: **not needed yet**. Taiga's `resources/translations` holds only English plural forms, so there's nothing to convert. Revisit when there are translators
- [x] Logging to `<data>/logs/patchouli_<date>.log`, plus `--debug`/`--verbose` CLI flags

### Phase 7: Data migration from Taiga (1 week) ✅
- [x] Import from a Taiga **v2** data folder (`crates/compat/src/v2.rs`): `media.sqlite` opened read-only and not migrated, `settings.json` merged key by key (unknown keys and wrong types skipped), username from `accounts.json`. Taiga v2 uses JSON, not INI
- [x] Import from a Taiga **v1** data folder (`crates/compat/src/v1.rs`, port of `compat/*`): invalid character references removed, the extra `<meta>` root handled, anime with the active service's `<id name="…">`, list, history (local times), the unsent queue applied to entries with the matching dirty fields (`mode="delete"` → pending delete), `settings.xml` mapped to v2 keys, per-anime folders and alternative titles
- [x] Login tokens are never imported (they belong to Taiga's application); the user logs in again
- [x] First-run prompt on Home when Taiga data is found in the default locations and the local list is empty ("Import" / "Not now", remembered in `meta.taiga_import`), plus Settings › Advanced › Import from Taiga with a folder picker (portable Taiga folders too). Importing over a local list asks first; the import is one savepoint

### Phase 8: Release
- [x] Windows release script (`scripts/release.ps1` + `cargo-packager`) for NSIS, MSI, custom Iced setup window (`setup/`) and portable ZIP, with optional Authenticode signing
- [x] Built-in minisign updater (`app/src/update.rs`) and Settings controls with HTTPS-only URLs, version-bound installer signatures (minisign trusted comment), and a GitHub Releases manifest (`latest.json`)
- [x] Daily refresh of episode relations and player definitions from upstream
- [x] Local panic reports. Uploads are deferred until a reporting destination is chosen
- [x] Recognition report export for beta comparisons
- [ ] Verify Authenticode with a release certificate and install a signed update from a published release
- [ ] Run the beta with power users and compare recognition against Taiga

### Phase 9: v1 feature parity and cross-platform ✅ (done before phase 8)
- [x] Torrents (`crates/feed`, port of v1 `track/feed*`): RSS 2.0 with each site's quirks (Tokyo Toshokan, Nyaa, AnimeTosho, AniDex, ACG.RIP/acgnx, SubsPlease, AnimeBytes, Minglong, NyaaPantsu), recognition and categories, Taiga's filter engine (conditions, `%watched%`-style variables, select/discard/prefer with strong and weak preferences), its 10 presets and 6 default filters, the download archive, downloads with `.torrent` validation or magnet links, BitTorrent client arguments (aria2, Deluge, PicoTorrent, qBittorrent, Transmission, µTorrent), automatic checks with notify or download. Filters are stored in `settings.json` (`torrents.filters`, Taiga's shortcodes); v1 `settings.xml` torrent settings and filters are imported. Checked against live Tokyo Toshokan and Nyaa feeds
- [x] Seasons page: every anime of a season from AniList (all pages) or MyAnimeList, grouped by type, sortable
- [x] Profile page: account picture and link, Taiga's statistics (time watched and left, mean score and deviation, score distribution) plus status, type, genre and monthly history breakdowns
- [x] Linux detection: MPRIS over D-Bus (`zbus`), `xesam:url`/`xesam:title`; browsers report URL and title. macOS detection: AppleScript for VLC, QuickTime Player, Safari and Chromium browsers that are already running (IINA, mpv and Firefox have no AppleScript). **Compile-checked (`cargo clippy --target x86_64-unknown-linux-gnu` / `aarch64-apple-darwin`) and unit-tested, not yet run on those systems.** "Pause when unfocused" is Windows-only
- [ ] Linux/macOS builds of the whole app (keyring backends, bundling) belong with phase 8

**Rough total for a Windows MVP (phases 0–8): about 4–6 months for one developer, or about 3 months for two.**

---

## 6. Testing strategy

- **Parity tests against the C++ build.** Build Taiga `develop` once and use it as an oracle: dump recognition results and update decisions for a corpus of filenames and states, then assert the Rust output matches.
- **Unit tests:** anitomy (`data.json`), normalize, relations parser, update decision table, queue merge/reconcile, rating conversions, Discord/webhook JSON.
- **HTTP fixtures:** `wiremock` + recorded responses per service (with tokens scrubbed).
- **Windows detection:** manual test matrix per player and browser, plus a small fake-player test exe that sets window titles and opens files, for CI.
- **UI:** unit tests for view-model/state logic in `app/src/ui/` and manual smoke tests in portable dev mode.

---

## 7. Risks and mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| GPL-3.0 obligations | Legal | Decide in phase 0. Keep attribution and license headers if porting |
| `open_files` handle enumeration hangs or needs privileges | Detection breaks for some players | Worker thread with timeout, skip non-file handle types, fall back to window title |
| UI Automation from Rust is verbose and fragile | Streaming detection gaps | Isolate it in its own module and thread, port anisthesia's tree-walk logic exactly, defer if needed |
| Recognition accuracy regressions | Wrong episodes get updated | Oracle parity tests, keep the Confirm phase on by default during beta |
| API changes and rate limits (MAL, Kitsu, AniList) | Sync failures | Centralised retry/backoff, surfacing `last_error` per queue item in the UI |
| Large lists (thousands of entries) | UI jank | Virtualised table/grid views with fixed row heights and filtered/sorted caches in `app/src/ui/` |
| OAuth redirect handling in a desktop app | Login friction | Local loopback callback server (`http://localhost:47312/callback/<service>`) |

---

## 8. Immediate next steps

1. Register OAuth apps on AniList and MyAnimeList, plus a Discord application.
2. Verify Authenticode signing with a release certificate and test installing a signed update from a published GitHub release.
3. Run the beta with power users and compare recognition against Taiga.

### Taiga 1.x comparison

Taiga 1.x is on the `master` branch of erengy/taiga (1.4.1, March 2024). Its `src/` is identical to the `src/v1` snapshot in `develop` that the phases above ported from (8 debug-only lines differ). These are the 1.x features Patchouli doesn't have yet, by value to users:

**High**
- [ ] **Streaming sites** (`track/media_stream.cpp`): match the browser's URL to a site (ADN, AnimeLab, ANN, Bilibili, Jellyfin, Plex, Roku Channel, Tubi, Veoh, VIZ, VRV, Wakanim, Yahoo View, YouTube) and take the title with that site's pattern; clean browser titles ("New Tab", " - Audio playing"); a switch per site. Patchouli parses any browser window title, so it can both miss episodes and match unrelated pages
- [x] **Available episodes** (`app/src/available.rs`): the library is scanned a few seconds after start, every 30 minutes, and 5 s after files are added, renamed or removed in a watched folder (`notify`); files under 10 MB are skipped. The list and Home mark entries whose next episode is on disk, the progress bar shows the episodes on disk, and they can be listed first. Torrent filters and the Library page use the same scan. Imported from 1.x's `settings.xml`. Checked in the app: a copied-in episode was found 5 s later
- [ ] **Ask before updating** (`account/update/asktoconfirm`, on by default in 1.x) and **update only the next episode** (`outofrange`). Patchouli asks only when an episode skips ahead
- [x] **Recognition notifications**: "Now playing" with the anime, episode/total and group, or "Not in your list" with the parsed title; each can be turned off. ("Go to Now playing" isn't needed: Home shows it)
- [x] **Start with Windows** (`auto-launch`, starts in the tray) and minimise to tray

**Medium**
- [ ] Announcement formats: 1.x's script language (`taiga/script.cpp`: `%title%`, `$if(...)`) for Discord and HTTP text; Discord options to show the group, elapsed time and username
- [ ] Recognition: ignored strings (removed before parsing) and a switch for looking up parent folders
- [x] List: double-click and middle-click actions (Settings › Application, Taiga's six choices and defaults, imported from 1.x), plus multi-select (Ctrl/Shift+click, Ctrl+A) with a menu that sets status or score, marks the next episode, copies or removes for every selected anime
- [ ] Play episodes with a chosen player (`recognition/mediaplayers/launchpath`) instead of the default app
- [ ] "Search torrents for this anime" in the anime menu, and user-defined external links (`program/general/externallinks`)
- [x] Seasons: group by type, airing status or list status (with "Not in list"); sort by popularity, score, title, airing date or episodes; Details tiles (title bar coloured by airing status, aired dates, episodes, genres, studios, score, popularity, synopsis) or Images with a details tooltip; filter by title, genre, tag or studio; pick any season and year; refresh; middle-click opens the page; the season, grouping, sort and view are remembered
- [x] Stats: local data on Profile (cached posters and saved torrent files, count and size), with a button to clear the poster cache
- [ ] Kitsu (deferred since phase 2)

**Not ported** (obsolete or not needed): mIRC and Twitter announcements, SSL revocation and connection-reuse switches, hiding the sidebar, the memory timer, translations

