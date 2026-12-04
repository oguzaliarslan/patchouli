//! Dated copies of the local data, made daily and kept up to a number.
//!
//! Each backup is a folder in `backups/` named by its local time
//! (`2026-11-22_093000`), holding a copy of the database (written with
//! `VACUUM INTO`, which is safe while it's open), settings, accounts and the
//! torrent archive.
//!
//! Restoring can't replace the open database, so it copies the backup to
//! `restore/` and restarts; [`apply_pending_restore`] moves the files into
//! place before anything is opened.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::host::AppHandle;
use serde::Serialize;

use crate::AppState;
use crate::error::{CommandError, CommandResult};

const BACKUPS_DIR: &str = "backups";
const RESTORE_DIR: &str = "restore";
/// Copied as they are; the database is written separately.
const FILES: [&str; 3] = [
    patchouli_settings::FILE_NAME,
    patchouli_sync::accounts::FILE_NAME,
    crate::torrents::ARCHIVE_FILE,
];
const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);
const NAME_FORMAT: &str = "%Y-%m-%d_%H%M%S";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub name: String,
    /// Unix seconds.
    pub time: i64,
    /// Bytes, all files.
    pub size: u64,
}

fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(BACKUPS_DIR)
}

fn parse_backup_name(name: &str) -> Option<(i64, u32)> {
    let (date, rest) = name.split_once('_')?;
    let (hms, suffix) = match rest.split_once('-') {
        Some((hms, s)) => {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let n = s.parse::<u32>().ok()?;
            if n == 0 {
                return None;
            }
            (hms, n)
        }
        None => (rest, 0),
    };
    if date.len() != 10 || hms.len() != 6 {
        return None;
    }
    let timestamp = format!("{date}_{hms}");
    let time = chrono::NaiveDateTime::parse_from_str(&timestamp, NAME_FORMAT).ok()?;
    let unix = time
        .and_local_timezone(chrono::Local)
        .earliest()?
        .timestamp();
    Some((unix, suffix))
}

fn parse_time(name: &str) -> Option<i64> {
    parse_backup_name(name).map(|(time, _)| time)
}

/// Backups, newest first. Folders not named like a backup are left out.
fn list(data_dir: &Path) -> Vec<BackupInfo> {
    let Ok(dir) = std::fs::read_dir(backups_dir(data_dir)) else {
        return Vec::new();
    };
    let mut result: Vec<(u32, BackupInfo)> = dir
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let (time, suffix) = parse_backup_name(&name)?;
            let size = std::fs::read_dir(e.path())
                .into_iter()
                .flatten()
                .filter_map(|f| f.ok()?.metadata().ok())
                .map(|m| m.len())
                .sum();
            Some((suffix, BackupInfo { name, time, size }))
        })
        .collect();
    result.sort_by(|(sa, a), (sb, b)| {
        b.time
            .cmp(&a.time)
            .then_with(|| sb.cmp(sa))
            .then_with(|| b.name.cmp(&a.name))
    });
    result.into_iter().map(|(_, info)| info).collect()
}

/// Atomically creates a brand-new backup directory under `root`, adding a
/// `-1`, `-2`, ... suffix if a backup was already made in the same second.
fn allocate_backup_dir(root: &Path, base: &str) -> std::io::Result<(String, PathBuf)> {
    std::fs::create_dir_all(root)?;
    for suffix in 0u32..1000 {
        let name = if suffix == 0 {
            base.to_owned()
        } else {
            format!("{base}-{suffix}")
        };
        let dir = root.join(&name);
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok((name, dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "Too many backups in the same second.",
    ))
}

/// Writes a new backup and removes the oldest beyond `keep`.
fn create(state: &AppState) -> CommandResult<BackupInfo> {
    create_inner(state, None)
}

/// Writes a new backup and prunes old ones, never deleting `protect`.
fn create_inner(state: &AppState, protect: Option<&str>) -> CommandResult<BackupInfo> {
    let base = chrono::Local::now().format(NAME_FORMAT).to_string();
    let (name, dir) = allocate_backup_dir(&backups_dir(&state.data_dir), &base)?;
    let result = (|| -> CommandResult<()> {
        let db_copy = dir.join(patchouli_db::FILE_NAME);
        let db = state.db.lock()?;
        db.execute("VACUUM INTO ?1", [db_copy.to_string_lossy().as_ref()])
            .map_err(|e| CommandError::new(format!("Couldn't copy the database: {e}")))?;
        drop(db);
        for file in FILES {
            let source = state.data_dir.join(file);
            if source.is_file() {
                std::fs::copy(&source, dir.join(file))?;
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        // Safe: `allocate_backup_dir` only returns a freshly created directory.
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    prune(
        &state.data_dir,
        state.settings.get().app_backup_keep.max(1) as usize,
        protect,
    );
    list(&state.data_dir)
        .into_iter()
        .find(|b| b.name == name)
        .ok_or_else(|| CommandError::new("The backup wasn't saved."))
}

fn prune(data_dir: &Path, keep: usize, protect: Option<&str>) {
    for old in list(data_dir).into_iter().skip(keep) {
        if protect.is_some_and(|p| p == old.name) {
            continue;
        }
        if let Err(e) = std::fs::remove_dir_all(backups_dir(data_dir).join(&old.name)) {
            log::warn!("Couldn't remove old backup {}: {e}", old.name);
        }
    }
}

fn is_sharing_violation(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::PermissionDenied
        || matches!(err.raw_os_error(), Some(32 | 33))
}

fn retry_fs<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    const ATTEMPTS: usize = 40;
    const DELAY: Duration = Duration::from_millis(50);
    for attempt in 0..ATTEMPTS {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) if is_sharing_violation(&e) && attempt + 1 < ATTEMPTS => {
                std::thread::sleep(DELAY);
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

/// Moves a backup staged by [`backup_restore`] into place. Call before the
/// settings and database are opened.
pub fn apply_pending_restore(data_dir: &Path) {
    let staged = data_dir.join(RESTORE_DIR);
    if !staged.is_dir() {
        return;
    }
    let mut all_ok = true;
    let db = staged.join(patchouli_db::FILE_NAME);
    if db.is_file() {
        // The write-ahead log belongs to the database being replaced.
        for suffix in ["-wal", "-shm"] {
            let sidecar = data_dir.join(format!("{}{suffix}", patchouli_db::FILE_NAME));
            if sidecar.exists()
                && let Err(e) = retry_fs(|| std::fs::remove_file(&sidecar))
                && e.kind() != std::io::ErrorKind::NotFound
            {
                log::error!("Removing {}: {e}", sidecar.display());
                all_ok = false;
            }
        }
    }
    for file in FILES.iter().copied().chain([patchouli_db::FILE_NAME]) {
        let source = staged.join(file);
        if source.is_file() {
            let target = data_dir.join(file);
            if let Err(e) = retry_fs(|| std::fs::copy(&source, &target)) {
                log::error!("Restoring {file}: {e}");
                all_ok = false;
            }
        }
    }
    if all_ok {
        let _ = std::fs::remove_dir_all(&staged);
        log::info!("Restored a backup");
    } else {
        log::warn!(
            "Backup restore did not complete cleanly; keeping staged files to retry on next start"
        );
    }
}

/// Backs up once a day while backups are on.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    crate::host::spawn(async move {
        let mut tick = tokio::time::interval(CHECK_INTERVAL);
        loop {
            tick.tick().await;
            let handle = app.clone();
            let _ = crate::host::spawn_blocking(move || {
                let state = handle.state();
                if !state.settings.get().app_backup_enabled {
                    return;
                }
                let today = chrono::Local::now().format("%Y-%m-%d").to_string();
                if list(&state.data_dir)
                    .iter()
                    .any(|b| b.name.starts_with(&today))
                {
                    return;
                }
                match create(state) {
                    Ok(b) => log::info!("Backed up to {}", b.name),
                    Err(e) => log::warn!("Daily backup: {}", e.message),
                }
            })
            .await;
        }
    });
}

pub fn backups_get(state: &AppState) -> Vec<BackupInfo> {
    list(&state.data_dir)
}

pub fn backup_now(state: &AppState) -> CommandResult<BackupInfo> {
    create(state)
}

pub fn backup_open_folder(_app: AppHandle, state: &AppState) -> CommandResult<()> {
    let dir = backups_dir(&state.data_dir);
    std::fs::create_dir_all(&dir)?;
    crate::host::open_path(&dir)
        .map_err(|e| CommandError::new(format!("Couldn't open the folder: {e}")))
}

/// Backs up the current data, stages backup `name` and restarts to apply it.
pub fn backup_restore(app: AppHandle, state: &AppState, name: String) -> CommandResult<()> {
    if parse_time(&name).is_none() {
        return Err(CommandError::new("No such backup."));
    }
    let source = backups_dir(&state.data_dir).join(&name);
    if !source.join(patchouli_db::FILE_NAME).is_file() {
        return Err(CommandError::new("That backup has no database."));
    }
    // Back up current data so the restore can be undone, while protecting
    // `name` from being pruned before we stage it.
    create_inner(state, Some(&name))?;
    let staged = state.data_dir.join(RESTORE_DIR);
    let _ = std::fs::remove_dir_all(&staged);
    std::fs::create_dir_all(&staged)?;
    for entry in std::fs::read_dir(&source)? {
        let entry = entry?;
        if entry.path().is_file() {
            std::fs::copy(entry.path(), staged.join(entry.file_name()))?;
        }
    }
    app.restart();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_local_times() {
        assert!(parse_time("2026-11-22_093000").is_some());
        assert!(parse_time("2026-11-22_093000-1").is_some());
        assert!(parse_time("2026-11-22_093000-0").is_none());
        assert!(parse_time("2026-11-22_093000-").is_none());
        assert!(parse_time("2026-11-22").is_none());
        assert!(parse_time("../media").is_none());
        assert!(parse_time("2026-11-22_093000-../x").is_none());
    }

    #[test]
    fn allocates_unique_same_second_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(BACKUPS_DIR);
        let (n0, p0) = allocate_backup_dir(&root, "2026-11-22_093000").unwrap();
        let (n1, p1) = allocate_backup_dir(&root, "2026-11-22_093000").unwrap();
        let (n2, p2) = allocate_backup_dir(&root, "2026-11-22_093000").unwrap();
        assert_eq!(n0, "2026-11-22_093000");
        assert_eq!(n1, "2026-11-22_093000-1");
        assert_eq!(n2, "2026-11-22_093000-2");
        assert!(p0.is_dir() && p1.is_dir() && p2.is_dir());
    }

    #[test]
    fn lists_newest_first_and_prunes() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "2026-11-20_090000",
            "2026-11-22_090000",
            "2026-11-21_090000",
            "notes",
        ] {
            std::fs::create_dir_all(dir.path().join(BACKUPS_DIR).join(name)).unwrap();
        }
        std::fs::write(
            dir.path()
                .join(BACKUPS_DIR)
                .join("2026-11-22_090000")
                .join(patchouli_db::FILE_NAME),
            b"1234",
        )
        .unwrap();
        let names = |d: &Path| list(d).into_iter().map(|b| b.name).collect::<Vec<_>>();
        assert_eq!(
            names(dir.path()),
            [
                "2026-11-22_090000",
                "2026-11-21_090000",
                "2026-11-20_090000"
            ]
        );
        assert_eq!(list(dir.path())[0].size, 4);
        // Protecting the oldest backup prevents pruning it.
        prune(dir.path(), 2, Some("2026-11-20_090000"));
        assert_eq!(
            names(dir.path()),
            [
                "2026-11-22_090000",
                "2026-11-21_090000",
                "2026-11-20_090000"
            ]
        );
        prune(dir.path(), 2, None);
        assert_eq!(
            names(dir.path()),
            ["2026-11-22_090000", "2026-11-21_090000"]
        );
        // Not a backup, so never removed.
        assert!(dir.path().join(BACKUPS_DIR).join("notes").is_dir());
    }

    #[test]
    fn applies_a_staged_restore() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        std::fs::write(data.join(patchouli_db::FILE_NAME), b"current").unwrap();
        std::fs::write(data.join("media.sqlite-wal"), b"log").unwrap();
        std::fs::write(data.join(patchouli_settings::FILE_NAME), b"{}").unwrap();
        std::fs::create_dir_all(data.join(RESTORE_DIR)).unwrap();
        std::fs::write(data.join(RESTORE_DIR).join(patchouli_db::FILE_NAME), b"old").unwrap();

        apply_pending_restore(data);
        assert_eq!(
            std::fs::read(data.join(patchouli_db::FILE_NAME)).unwrap(),
            b"old"
        );
        assert!(!data.join("media.sqlite-wal").exists());
        // Files the backup didn't have are kept.
        assert!(data.join(patchouli_settings::FILE_NAME).is_file());
        assert!(!data.join(RESTORE_DIR).exists());
    }
}
