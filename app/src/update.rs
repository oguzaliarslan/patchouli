//! App updates from GitHub Releases.
//!
//! Releases come from [`GITHUB_REPO`]; a build can use another repository
//! with `TRACKER_GITHUB_REPO=owner/repo`. The repository must be public.
//! Releases carry a `latest.json` (written by `scripts/release.ps1`) and NSIS
//! installers signed with the updater's minisign key, whose public half is
//! [`PUBLIC_KEY`]. Manifest and signatures use the same format as before.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::error::{CommandError, CommandResult};
use crate::host::{AppHandle, Event};

/// The updater's minisign public key, base64-encoded.
const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IERFMDg2NzY3MzcyRUI4RkQKUldUOXVDNDNaMmNJM2tBV2RKanY5L3RINWVEYW5rSStFbjlsZGRnUThyQ3J0NERIN3J1SW8vaVEK";
/// The manifest entry for this platform.
const PLATFORM: &str = "windows-x86_64";

/// `owner/repo` that releases are published to.
pub const GITHUB_REPO: Option<&str> = match option_env!("TRACKER_GITHUB_REPO") {
    Some(repo) => Some(repo),
    None => Some("oguzaliarslan/patchouli"),
};

/// The manifest URL for a repository.
pub fn manifest_url(repo: &str) -> Option<String> {
    let repo = repo.trim().trim_matches('/');
    let valid = repo.split_once('/').is_some_and(|(owner, name)| {
        !owner.is_empty() && !name.is_empty() && name != "." && name != ".." && !name.contains('/')
    }) && repo
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'));
    valid.then(|| format!("https://github.com/{repo}/releases/latest/download/latest.json"))
}

/// `latest.json`.
#[derive(Deserialize)]
struct Manifest {
    version: String,
    notes: Option<String>,
    pub_date: Option<String>,
    platforms: HashMap<String, PlatformEntry>,
}

#[derive(Deserialize)]
struct PlatformEntry {
    url: String,
    signature: String,
}

/// A newer release, ready to download.
struct Update {
    info: UpdateInfo,
    url: String,
    signature: String,
}

#[derive(Default)]
pub struct Updates {
    /// The update found by the last check, ready to install.
    pending: Mutex<Option<Update>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// A repository was set at build time.
    pub configured: bool,
    pub available: Option<UpdateInfo>,
}

fn newer(manifest: Manifest) -> CommandResult<Option<Update>> {
    let current = semver::Version::parse(crate::host::VERSION)?;
    let latest = semver::Version::parse(manifest.version.trim_start_matches('v'))?;
    if latest <= current {
        return Ok(None);
    }
    let Some(entry) = manifest.platforms.get(PLATFORM) else {
        return Ok(None);
    };
    Ok(Some(Update {
        info: UpdateInfo {
            version: latest.to_string(),
            current_version: current.to_string(),
            notes: manifest.notes.filter(|n| !n.trim().is_empty()),
            date: manifest.pub_date,
        },
        url: entry.url.clone(),
        signature: entry.signature.clone(),
    }))
}

async fn check(app: &AppHandle) -> CommandResult<Option<UpdateInfo>> {
    let state = app.state();
    if state.portable {
        return Err(CommandError::new(
            "Download a new portable ZIP from GitHub Releases.",
        ));
    }
    let url = GITHUB_REPO
        .and_then(manifest_url)
        .ok_or_else(|| CommandError::new("Updates aren't set up in this build."))?;
    let manifest: Manifest = patchouli_sync::http::client()
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let update = newer(manifest)?;
    let info = update.as_ref().map(|u| u.info.clone());
    *state
        .updates
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = update;
    if let Some(info) = &info {
        log::info!("Update available: {}", info.version);
        app.emit(Event::UpdateAvailable);
    }
    Ok(info)
}

pub fn update_status(state: &AppState) -> UpdateStatus {
    let pending = state
        .updates
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    UpdateStatus {
        configured: !state.portable && GITHUB_REPO.and_then(manifest_url).is_some(),
        available: pending.as_ref().map(|u| u.info.clone()),
    }
}

pub async fn update_check(app: AppHandle) -> CommandResult<Option<UpdateInfo>> {
    check(&app).await
}

/// Checks `data` against a base64-encoded minisign signature.
fn verify(data: &[u8], signature: &str) -> CommandResult<()> {
    let decode = |text: &str| -> CommandResult<String> {
        let bytes = base64::engine::general_purpose::STANDARD.decode(text.trim())?;
        Ok(String::from_utf8(bytes)?)
    };
    let key = minisign_verify::PublicKey::decode(&decode(PUBLIC_KEY)?)?;
    let signature = minisign_verify::Signature::decode(&decode(signature)?)?;
    key.verify(data, &signature, true)
        .map_err(|_| CommandError::new("The update's signature doesn't match. Try again later."))
}

/// Downloads the pending update, checks its signature and starts the
/// installer, which replaces this copy and starts it again.
pub async fn update_install(app: AppHandle) -> CommandResult<()> {
    let state = app.state();
    if state.portable {
        return Err(CommandError::new(
            "Download a new portable ZIP from GitHub Releases.",
        ));
    }
    let update = state
        .updates
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .ok_or_else(|| CommandError::new("There's no update to install. Check again."))?;
    let mut response = patchouli_sync::http::client()
        .get(&update.url)
        .send()
        .await?
        .error_for_status()?;
    let total = response.content_length();
    let mut data = Vec::with_capacity(usize::try_from(total.unwrap_or(0)).unwrap_or(0));
    while let Some(chunk) = response.chunk().await? {
        data.extend_from_slice(&chunk);
        app.emit(Event::UpdateProgress {
            downloaded: data.len() as u64,
            total,
        });
    }
    verify(&data, &update.signature)?;
    log::info!("Update downloaded; installing");

    let folder = tempfile::Builder::new()
        .prefix("patchouli-update")
        .tempdir()?
        .keep();
    let installer = folder.join(format!("Patchouli_{}_x64-setup.exe", update.info.version));
    std::fs::write(&installer, &data)?;
    // Passive: only a progress window. /R starts the app again afterwards.
    std::process::Command::new(&installer)
        .args(["/P", "/R"])
        .spawn()
        .map_err(|e| CommandError::new(format!("Couldn't start the installer: {e}")))?;
    crate::instance::release();
    std::process::exit(0);
}

/// Checks once, a little after start, when enabled.
pub fn start(app: &AppHandle) {
    let state = app.state();
    if state.portable || !state.settings.get().app_check_for_updates || GITHUB_REPO.is_none() {
        return;
    }
    let app = app.clone();
    crate::host::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        match check(&app).await {
            Ok(Some(info)) => crate::host::notify(
                "Update available",
                &format!(
                    "Patchouli {} is available. Install it from Settings › Application.",
                    info.version
                ),
            ),
            Ok(None) => {}
            Err(e) => log::warn!("Update check: {}", e.message),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_urls() {
        assert_eq!(
            manifest_url("someone/patchouli").unwrap(),
            "https://github.com/someone/patchouli/releases/latest/download/latest.json"
        );
        assert!(manifest_url("someone").is_none());
        assert!(manifest_url("a/b/c").is_none());
        assert!(manifest_url("a/b?x=1").is_none());
    }

    #[test]
    fn only_newer_versions_are_offered() {
        let manifest = |version: &str| Manifest {
            version: version.into(),
            notes: Some(String::new()),
            pub_date: None,
            platforms: HashMap::from([(
                PLATFORM.to_string(),
                PlatformEntry {
                    url: "https://example.com/setup.exe".into(),
                    signature: String::new(),
                },
            )]),
        };
        assert!(newer(manifest("0.0.1")).unwrap().is_none());
        assert!(newer(manifest(crate::host::VERSION)).unwrap().is_none());
        let update = newer(manifest("v99.0.0")).unwrap().unwrap();
        assert_eq!(update.info.version, "99.0.0");
        assert_eq!(update.info.notes, None);
    }

    #[test]
    fn rejects_a_bad_signature() {
        assert!(verify(b"data", "not base64").is_err());
    }
}
