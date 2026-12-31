# Development

## What you need (Windows)

- Rust stable (`rustup default stable`)
- Visual Studio Build Tools with "Desktop development with C++"
- For installers: `cargo install cargo-packager --locked`

## Running it

```powershell
cargo run -p patchouli
```

That builds and opens the app window. To log in from a dev build, set the client IDs first (see [Setup](setup.md#logging-in)).

`cargo build -p patchouli --release`, then `cargo packager -p patchouli --release --formats nsis`, makes an installer in `target\release\bundle\`. For the MSI, the portable ZIP and signing, see [Releases](releases.md). `cargo test --workspace` runs the tests.

## Working on the UI without touching your data

Put an empty file named `portable` next to `target\debug\patchouli.exe`. The dev build then keeps its data in `target\debug\data\` instead of your real profile, and doesn't change "Start with Windows". Delete the file to go back.

The UI is [Iced](https://iced.rs), in `app/src/ui/`: `mod.rs` holds the window, shared data and backend calls, `theme.rs` the colour tokens and widget styles, and `pages/` one module per page. View choices (list tab, sort, layout) are kept in `settings.json` under `ui.*` keys.

## Testing detection

To see what player detection finds right now:

```bash
cargo run -p patchouli-detect --example detect
```

To test without a real player, build the fake one:

```bash
cargo build -p patchouli-detect --example fake_player
```

Copy it to a player's file name (for example `mpc-hc64.exe`) and run it with `<window class> <title> <file> <seconds>`. It opens the file and shows a window with that class and title.

## Where things are

```
crates/
  core/         anime, manga, list entries, dates, seasons
  db/           SQLite storage (upgrades older databases, Taiga 2's included)
  settings/     settings.json, in Taiga 2's format
  anitomy/      file name parser, a port of Anitomy checked against the C++ original
  detect/       player detection (Windows: a port of Anisthesia; Linux: MPRIS; macOS: AppleScript)
  recognition/  title matching, anime-relations, library scanning
  track/        deciding when an episode counts as watched
  sync/         AniList and MyAnimeList, logins, the queue of unsent changes
  compat/       Taiga 1.x and 2 importers
  feed/         torrent feeds and filters
  manga/        manga sources for the reader: MangaDex, MangaKatana, Atsumaru
app/            the app itself: backend services, tray, poster cache, bundled data
  src/ui/       the Iced user interface
setup/          the custom setup window around the NSIS installer
```

## Logs

Logs are in the `logs` folder of the data folder, one file per day. Normally only warnings and errors are written. Start the app with `--debug` or `--verbose` for more; debug builds always write debug messages.

If the app crashes, the last Rust panic is in `logs\panic.log`. Have a look before attaching it to a bug report.

## When recognition gets it wrong

Try the same file name in Patchouli and in Taiga with the same list and library settings. In Settings › Media players, test the file name, then click **Copy recognition report**. Note which anime and episode each app picked. Check the copied report before you share it, since it contains your file paths.

## Tests that don't run by default

- One writes to Windows Credential Manager: `cargo test -p patchouli -- --ignored`.
- Three use the real manga websites: `cargo test -p patchouli-manga --test live -- --ignored`. Run them when a source stops working.
