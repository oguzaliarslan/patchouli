# Releases

## Building the packages

From the project folder:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/release.ps1
```

This builds the NSIS installer, the MSI, the custom setup window and a portable ZIP, and puts them in a new folder under `target\releases`. Add `-NsisOnly` to skip the MSI.

| File | What it's for |
|---|---|
| `Patchouli_<version>_x64-installer.exe` | The one to give people: our own setup window (see below) |
| `patchouli_<version>_x64-setup.exe` | The plain NSIS installer from `cargo-packager`. The updater downloads this one, so always attach it to releases |
| `patchouli_<version>_x64_en-US.msi` | For people or tools that need an MSI |
| `Patchouli_<version>_x64-portable.zip` | No install; unzip and run |

## The setup window

`setup/` is a small Iced app. It embeds the NSIS installer and runs it silently (`/S /D=<folder>`), showing its own welcome, options, progress and finish screens. It follows the Windows light or dark setting. Because NSIS still does the work, the uninstall entry, shortcuts and updates behave exactly as with the plain installer.

- Progress is the bytes the NSIS process has written, against the size of `patchouli.exe` plus `resources/`, which the release script measures and builds in. (Watching the install folder doesn't work: NSIS gives installed files their build-time timestamps.)
- Silent NSIS always makes a desktop shortcut; the setup window deletes it afterwards if "Desktop shortcut" was unticked. On updates that box starts in whatever state the shortcut is in.
- Downgrades are blocked when a newer version is already installed, both in the setup window and in the NSIS/MSI packages (`allow-downgrades = false`).
- `cargo build -p patchouli-setup` without the release script gives a development build with no installer inside; it opens, but Install only shows a notice.
- Neither the setup window nor the app needs WebView2.

Set the AniList and MyAnimeList client IDs before you run it, or people won't be able to log in (see [Setup](setup.md#logging-in)).

## Signing

To sign the packages, set `PATCHOULI_SIGNING_THUMBPRINT` to the thumbprint of an Authenticode certificate in your Windows certificate store, with its private key. Without it you get unsigned packages, and Windows SmartScreen warns people when they run the installer.

## Updates

Installed copies look for a new version when they start, if "Check for updates automatically" is on, and you can check by hand under Settings › Application. For the updater to accept a release, the download URL must be `https://` and the installer signature must cryptographically bind the release version in its minisign trusted comment (`file:patchouli_<version>_x64-setup.exe` or `version:<version>`):

1. Set `CARGO_PACKAGER_SIGN_PRIVATE_KEY` to the updater's private key (or its path), and `CARGO_PACKAGER_SIGN_PRIVATE_KEY_PASSWORD` to its password. The legacy `TAURI_SIGNING_PRIVATE_KEY` names are still accepted as a fallback. The public half is in `app/src/update.rs`.
2. Run the script with `-SignedUpdates`. `cargo-packager` signs each installer with `timestamp:<unix>\tfile:<filename>` in the minisign trusted comment, and the release script verifies that binding before writing `latest.json`. If signing manually with `minisign`, pass `-t "file:patchouli_<version>_x64-setup.exe"` (or include `version:<version>`).
3. Make a public GitHub release tagged `v<version>` and attach the installers, signatures, ZIP and `latest.json`.

The script points the updater at `oguzaliarslan/patchouli`. Use `-Repository owner/repo` to build for a different repository.

People using the portable ZIP update by closing the app and unzipping the new version over the old folder. Keep the `data` folder.

## Data that updates by itself

The daily check also downloads the latest episode relations and player list from their upstream projects. If that fails, the app keeps using the last copy it got, or the one it shipped with. A new player list takes effect after a restart. If you put your own `anime-relations.txt` in the data folder, that one is used instead.

## Installer artwork

The images in `app/installer/` are drawn by `scripts/installer_images.py`. To change them, edit the script and run `python scripts/installer_images.py` (you need Pillow).
