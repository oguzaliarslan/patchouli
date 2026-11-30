//! Patchouli's setup window.
//!
//! The window (ui/) is ours; the actual install is done by the Tauri-built
//! NSIS installer embedded in this exe, run silently. That keeps the uninstall
//! entry, shortcuts and the auto-updater (which downloads the NSIS installer)
//! exactly as Tauri expects.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    fs,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use windows::Win32::{
    Foundation::HANDLE,
    System::Threading::{GetProcessIoCounters, IO_COUNTERS},
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const PAYLOAD: &[u8] = include_bytes!(env!("PATCHOULI_PAYLOAD"));
const PAYLOAD_BYTES: &str = env!("PATCHOULI_PAYLOAD_BYTES");
const VERSION: &str = env!("PATCHOULI_VERSION");
const PRODUCT: &str = env!("PATCHOULI_PRODUCT");
const MAIN_BINARY: &str = "patchouli.exe";
const UNINSTALL_KEY: &str = concat!(
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall\",
    env!("PATCHOULI_PRODUCT")
);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Existing {
    dir: String,
    version: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    product: &'static str,
    version: &'static str,
    default_dir: String,
    existing: Option<Existing>,
    has_desktop_shortcut: bool,
    has_payload: bool,
}

#[derive(Clone, Serialize)]
struct Progress {
    percent: f64,
    file: String,
}

#[derive(Clone, Serialize)]
struct Finished {
    ok: bool,
    error: Option<String>,
}

fn existing_install() -> Option<Existing> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL_KEY).ok()?;
    let dir: String = key.get_value("InstallLocation").ok()?;
    let version: String = key.get_value("DisplayVersion").unwrap_or_default();
    Some(Existing { dir: dir.trim_matches('"').to_string(), version })
}

fn desktop_shortcut(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().desktop_dir().ok()?.join(format!("{PRODUCT}.lnk")))
}

#[tauri::command]
fn info(app: AppHandle) -> Info {
    let default_dir = std::env::var("LOCALAPPDATA")
        .map(|d| Path::new(&d).join(PRODUCT).display().to_string())
        .unwrap_or_default();
    Info {
        product: PRODUCT,
        version: VERSION,
        default_dir,
        existing: existing_install(),
        has_desktop_shortcut: desktop_shortcut(&app).is_some_and(|p| p.exists()),
        has_payload: !PAYLOAD.is_empty(),
    }
}

/// Folder picker. A chosen parent like `D:\Apps` becomes `D:\Apps\Patchouli`.
#[tauri::command]
async fn pick_folder(app: AppHandle, current: String) -> Option<String> {
    let mut dialog = app.dialog().file();
    if let Some(parent) = Path::new(&current).parent().filter(|p| p.is_dir()) {
        dialog = dialog.set_directory(parent);
    }
    let mut dir = dialog.blocking_pick_folder()?.into_path().ok()?;
    if dir.file_name().is_none_or(|n| !n.eq_ignore_ascii_case(PRODUCT)) {
        dir.push(PRODUCT);
    }
    Some(dir.display().to_string())
}

/// True when the installed app is running: Windows won't let us open a
/// running exe for writing.
#[tauri::command]
fn is_running(dir: String) -> bool {
    let exe = Path::new(&dir).join(MAIN_BINARY);
    exe.exists() && fs::OpenOptions::new().write(true).open(&exe).is_err()
}

#[tauri::command]
fn install(app: AppHandle, dir: String, desktop: bool) -> Result<(), String> {
    if PAYLOAD.is_empty() {
        return Err("This is a development build with no installer inside.".into());
    }
    let dir = PathBuf::from(dir.trim());
    if !dir.is_absolute() {
        return Err("Choose a full folder path, like C:\\Apps\\Patchouli.".into());
    }
    thread::spawn(move || {
        let result = run_install(&app, &dir, desktop);
        let finished = Finished { ok: result.is_ok(), error: result.err() };
        let _ = app.emit("finished", finished);
    });
    Ok(())
}

fn run_install(app: &AppHandle, dir: &Path, desktop: bool) -> Result<(), String> {
    let temp = tempfile::tempdir().map_err(|e| format!("Couldn't create a temporary folder: {e}"))?;
    let setup = temp.path().join(format!("{PRODUCT}-setup.exe"));
    fs::write(&setup, PAYLOAD).map_err(|e| format!("Couldn't unpack the installer: {e}"))?;

    let clock = Instant::now();
    let expected = PAYLOAD_BYTES.parse::<u64>().unwrap_or(0);

    // NSIS wants /D last and unquoted, even with spaces, so pass it raw.
    let mut child = Command::new(&setup)
        .arg("/S")
        .raw_arg(format!("/D={}", dir.display()))
        .spawn()
        .map_err(|e| format!("Couldn't start the installer: {e}"))?;

    // Progress = bytes the NSIS process has written so far. (File times are
    // no use: NSIS gives installed files the timestamps they were built with.)
    let mut shown = 0.0_f64;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        let written = bytes_written(&child);
        let percent = if expected > 0 {
            written as f64 / expected as f64 * 100.0
        } else {
            // No size to go on: ease towards the end over ~20 s.
            100.0 * (1.0 - (-clock.elapsed().as_secs_f64() / 8.0).exp())
        };
        shown = shown.max(percent.min(97.0));
        let file = if expected > 0 && written > 0 {
            format!("Copying files · {} of {}", megabytes(written.min(expected)), megabytes(expected))
        } else {
            "Copying files".to_string()
        };
        let _ = app.emit("progress", Progress { percent: shown, file });
        thread::sleep(Duration::from_millis(120));
    };

    if !status.success() {
        let code = status.code().unwrap_or(-1);
        return Err(match code {
            1 => "The installer was cancelled.".into(),
            2 => format!(
                "The installer stopped. A newer {PRODUCT} may already be installed, \
                 or the folder isn't writable."
            ),
            _ => format!("The installer stopped with code {code}."),
        });
    }

    // Silent NSIS always makes a desktop shortcut; drop it if unticked.
    if !desktop {
        if let Some(link) = desktop_shortcut(app) {
            let _ = fs::remove_file(link);
        }
    }
    let _ = app.emit("progress", Progress { percent: 100.0, file: String::new() });
    Ok(())
}

/// Bytes the process has written to disk (and anything else) since it started.
fn bytes_written(child: &Child) -> u64 {
    let mut counters = IO_COUNTERS::default();
    let handle = HANDLE(child.as_raw_handle());
    // SAFETY: `handle` belongs to `child`, which is alive for this call.
    match unsafe { GetProcessIoCounters(handle, &mut counters) } {
        Ok(()) => counters.WriteTransferCount,
        Err(_) => 0,
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

#[tauri::command]
fn launch(dir: String) -> Result<(), String> {
    Command::new(Path::new(&dir).join(MAIN_BINARY))
        .current_dir(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't open {PRODUCT}: {e}"))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![info, pick_folder, is_running, install, launch])
        .run(tauri::generate_context!())
        .expect("failed to start the setup window");
}
