//! App updates from GitHub Releases.
//!
//! Releases come from [`GITHUB_REPO`]; a build can use another repository
//! with `TRACKER_GITHUB_REPO=owner/repo`. The repository must be public.
//! Releases carry a `latest.json` (written by `scripts/release.ps1`) and NSIS
//! installers signed with the updater's minisign key, whose public half is
//! [`PUBLIC_KEY`]. Manifest and signatures use the same format as before.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::error::{CommandError, CommandResult};
use crate::host::{AppHandle, Event};

/// The updater's minisign public key, base64-encoded.
const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IERFMDg2NzY3MzcyRUI4RkQKUldUOXVDNDNaMmNJM2tBV2RKanY5L3RINWVEYW5rSStFbjlsZGRnUThyQ3J0NERIN3J1SW8vaVEK";
/// The manifest entry for this platform.
const PLATFORM: &str = "windows-x86_64";
/// Minimum time between progress events while downloading an update.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(80);
/// Maximum time to wait before emitting progress on a very slow connection.
const PROGRESS_MAX_INTERVAL: Duration = Duration::from_millis(250);
/// Minimum byte delta between throttled progress events when below `PROGRESS_MAX_INTERVAL`.
const PROGRESS_MIN_BYTES: u64 = 64 * 1024;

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
#[derive(Clone)]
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

fn is_https_url(url: &str) -> bool {
    reqwest::Url::parse(url)
        .is_ok_and(|parsed| parsed.scheme() == "https" && parsed.host_str().is_some())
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
    if !is_https_url(&entry.url) {
        return Err(CommandError::new(
            "The update's download link isn't HTTPS. Refusing to use it.",
        ));
    }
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

/// Extracts the version from a signed installer filename such as
/// `patchouli_0.2.0_x64-setup.exe` or `Patchouli_0.2.0_x64-setup.exe`.
fn signed_file_version(filename: &str) -> Option<&str> {
    let mut parts = filename.splitn(3, '_');
    let product = parts.next()?;
    let version = parts.next()?;
    let suffix = parts.next()?;
    if !product.eq_ignore_ascii_case("patchouli") {
        return None;
    }
    if !suffix.eq_ignore_ascii_case("x64-setup.exe") {
        return None;
    }
    Some(version.trim_start_matches('v'))
}

/// Checks that a minisign trusted comment cryptographically binds the expected
/// version via `version:<ver>` and/or `file:patchouli_<ver>_x64-setup.exe`.
fn trusted_comment_matches_version(comment: &str, expected_version: &str) -> bool {
    let expected = expected_version.trim_start_matches('v');
    if expected.is_empty() {
        return false;
    }
    let mut matched = false;
    for token in comment.split_ascii_whitespace() {
        if let Some(version) = token.strip_prefix("version:") {
            if version.trim_start_matches('v') != expected {
                return false;
            }
            matched = true;
        } else if let Some(file) = token.strip_prefix("file:") {
            if signed_file_version(file) != Some(expected) {
                return false;
            }
            matched = true;
        }
    }
    matched
}

/// Checks `data` against a base64-encoded minisign signature and verifies that
/// its trusted comment binds `expected_version`.
fn verify_with_key(
    public_key: &str,
    data: &[u8],
    signature: &str,
    expected_version: &str,
) -> CommandResult<()> {
    let decode = |text: &str| -> CommandResult<String> {
        let bytes = base64::engine::general_purpose::STANDARD.decode(text.trim())?;
        Ok(String::from_utf8(bytes)?)
    };
    let key = minisign_verify::PublicKey::decode(&decode(public_key)?)?;
    let signature = minisign_verify::Signature::decode(&decode(signature)?)?;
    key.verify(data, &signature, true)
        .map_err(|_| CommandError::new("The update's signature doesn't match. Try again later."))?;
    if !trusted_comment_matches_version(signature.trusted_comment(), expected_version) {
        return Err(CommandError::new(
            "The update's signature doesn't match this version. Try again later.",
        ));
    }
    Ok(())
}

/// Checks `data` against a base64-encoded minisign signature for `expected_version`.
fn verify(data: &[u8], signature: &str, expected_version: &str) -> CommandResult<()> {
    verify_with_key(PUBLIC_KEY, data, signature, expected_version)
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
        .clone()
        .ok_or_else(|| CommandError::new("There's no update to install. Check again."))?;
    if !is_https_url(&update.url) {
        return Err(CommandError::new(
            "The update's download link isn't HTTPS. Refusing to use it.",
        ));
    }
    let mut response = patchouli_sync::http::client()
        .get(&update.url)
        .send()
        .await?
        .error_for_status()?;
    let total = response.content_length();
    let mut data = Vec::with_capacity(usize::try_from(total.unwrap_or(0)).unwrap_or(0));
    let mut last_emit: Option<Instant> = None;
    let mut last_bytes: u64 = 0;
    while let Some(chunk) = response.chunk().await? {
        data.extend_from_slice(&chunk);
        let downloaded = data.len() as u64;
        let now = Instant::now();
        let should_emit = match last_emit {
            None => true,
            Some(prev) => {
                let elapsed = now.duration_since(prev);
                let delta = downloaded.saturating_sub(last_bytes);
                let enough_bytes = delta >= PROGRESS_MIN_BYTES
                    || total.is_some_and(|t| t > 0 && delta.saturating_mul(100) >= t);
                (elapsed >= PROGRESS_INTERVAL && enough_bytes)
                    || (elapsed >= PROGRESS_MAX_INTERVAL && delta > 0)
            }
        };
        if should_emit {
            last_emit = Some(now);
            last_bytes = downloaded;
            app.emit(Event::UpdateProgress { downloaded, total });
        }
    }
    let downloaded = data.len() as u64;
    if last_emit.is_none() || downloaded != last_bytes {
        app.emit(Event::UpdateProgress { downloaded, total });
    }
    verify(&data, &update.signature, &update.info.version)?;
    log::info!("Update downloaded; installing");

    let folder = tempfile::Builder::new()
        .prefix("patchouli-update")
        .tempdir()?;
    let installer = folder
        .path()
        .join(format!("Patchouli_{}_x64-setup.exe", update.info.version));
    std::fs::write(&installer, &data)?;
    // Passive: only a progress window. /R starts the app again afterwards.
    std::process::Command::new(&installer)
        .args(["/P", "/R"])
        .spawn()
        .map_err(|e| CommandError::new(format!("Couldn't start the installer: {e}")))?;
    let _ = folder.keep();
    *state
        .updates
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = None;
    crate::instance::release();
    app.emit(Event::Quit);
    Ok(())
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

    const TEST_PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEQzRjkxNDFCOUU3OTk4RDQKUldUVW1IbWVHeFQ1MDN0MHdRUE5FV1lKbEUxYW5XZnV3aWpoWTByVUNVQmxmSVl4a290eWFCQVkK";
    const TEST_PAYLOAD: &[u8] = b"patchouli-test-installer";
    // Signed with TEST_PUBLIC_KEY's secret half; trusted comment binds `file:patchouli_0.2.0_x64-setup.exe`.
    const TEST_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIGNhcmdvLXBhY2thZ2VyIHNlY3JldCBrZXkKUlVUVW1IbWVHeFQ1MHpFTTgxM1JHZnNKdnE5SmFpTFhTYWIyS1hpdGxGYWJsbEpod1RkQjFFbDIwSW42TlBhek1CejZxcXNESzQyMjZnUllyR0ZMRWxJOG5iNnE1OTF6ZVFZPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2NDAxOTUxCWZpbGU6cGF0Y2hvdWxpXzAuMi4wX3g2NC1zZXR1cC5leGUKVGMyVGs4b1lQK0YxZ0lMSHREYUZialBNM0NWWFN6S3JsN2Z1Y3E0ekcwZFpWc3BCN0NuUy8vMmpDdzRxVFdPWUFpT0VqZXd0M1lsMmU5eDg4eXk0REE9PQo=";

    fn sample_manifest(version: &str, url: &str) -> Manifest {
        Manifest {
            version: version.into(),
            notes: Some(String::new()),
            pub_date: None,
            platforms: HashMap::from([(
                PLATFORM.to_string(),
                PlatformEntry {
                    url: url.into(),
                    signature: String::new(),
                },
            )]),
        }
    }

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
        let url = "https://example.com/patchouli_99.0.0_x64-setup.exe";
        assert!(newer(sample_manifest("0.0.1", url)).unwrap().is_none());
        assert!(
            newer(sample_manifest(crate::host::VERSION, url))
                .unwrap()
                .is_none()
        );
        let update = newer(sample_manifest("v99.0.0", url)).unwrap().unwrap();
        assert_eq!(update.info.version, "99.0.0");
        assert_eq!(update.info.notes, None);
    }

    #[test]
    fn rejects_non_https_urls() {
        for bad in [
            "http://example.com/patchouli_99.0.0_x64-setup.exe",
            "file:///C:/setup.exe",
            "ftp://example.com/setup.exe",
            "https://",
            "not-a-url",
        ] {
            assert!(
                newer(sample_manifest("99.0.0", bad)).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
        assert!(
            newer(sample_manifest(
                "99.0.0",
                "https://github.com/oguzaliarslan/patchouli/releases/download/v99.0.0/patchouli_99.0.0_x64-setup.exe"
            ))
            .unwrap()
            .is_some()
        );
    }

    #[test]
    fn verifies_signed_version() {
        verify_with_key(TEST_PUBLIC_KEY, TEST_PAYLOAD, TEST_SIGNATURE, "0.2.0").unwrap();
        verify_with_key(TEST_PUBLIC_KEY, TEST_PAYLOAD, TEST_SIGNATURE, "v0.2.0").unwrap();
    }

    #[test]
    fn rejects_version_mismatch() {
        assert!(verify_with_key(TEST_PUBLIC_KEY, TEST_PAYLOAD, TEST_SIGNATURE, "0.3.0").is_err());
        assert!(verify_with_key(TEST_PUBLIC_KEY, TEST_PAYLOAD, TEST_SIGNATURE, "0.2.1").is_err());
    }

    #[test]
    fn rejects_a_bad_signature() {
        assert!(verify(b"data", "not base64", "0.2.0").is_err());
        assert!(
            verify_with_key(
                TEST_PUBLIC_KEY,
                b"tampered-installer",
                TEST_SIGNATURE,
                "0.2.0"
            )
            .is_err()
        );
        assert!(verify(TEST_PAYLOAD, TEST_SIGNATURE, "0.2.0").is_err());
    }

    #[test]
    fn trusted_comment_version_binding() {
        assert!(trusted_comment_matches_version(
            "timestamp:1\tfile:patchouli_0.2.0_x64-setup.exe",
            "0.2.0"
        ));
        assert!(trusted_comment_matches_version(
            "timestamp:1\tfile:Patchouli_0.2.0_x64-setup.exe",
            "0.2.0"
        ));
        assert!(trusted_comment_matches_version(
            "timestamp:1\tversion:0.2.0",
            "0.2.0"
        ));
        assert!(trusted_comment_matches_version(
            "timestamp:1\tfile:patchouli_0.2.0_x64-setup.exe\tversion:0.2.0",
            "0.2.0"
        ));
        assert!(!trusted_comment_matches_version(
            "timestamp:1\tfile:patchouli_0.1.0_x64-setup.exe\tversion:0.2.0",
            "0.2.0"
        ));
        assert!(!trusted_comment_matches_version(
            "timestamp:1\tfile:patchouli_0.2.0_x64_en-US.msi",
            "0.2.0"
        ));
        assert!(!trusted_comment_matches_version(
            "timestamp:1\tfile:other_0.2.0_x64-setup.exe",
            "0.2.0"
        ));
        assert!(!trusted_comment_matches_version("timestamp:1", "0.2.0"));
    }
}
