use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use futures_util::StreamExt;
use reqwest::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::AppHandle;
use tokio::{fs, io::AsyncWriteExt};
use url::Url;

const RELEASE_API: &str = "https://api.github.com/repos/kanezr/wilma-desktop/releases/latest";
const DOWNLOADS_BASE: &str = "https://github.com/kanezr/wilma-desktop/releases/download/";
const MAX_UPDATE_SIZE: u64 = 512 * 1024 * 1024;
const TEMP_INSTALLER_PREFIX: &str = "wilma-desktop-update-";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
static UPDATE_NONCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub version: String,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

struct UpdateCandidate {
    version: Version,
    notes: Option<String>,
    asset_url: Url,
    asset_size: u64,
    sha256: [u8; 32],
}

#[tauri::command]
pub async fn check_for_updates() -> Result<Option<UpdateInfo>, String> {
    let current_version = current_version()?;
    let candidate = fetch_candidate(current_version.clone()).await?;
    Ok(candidate.map(|candidate| UpdateInfo {
        current_version: current_version.to_string(),
        version: candidate.version.to_string(),
        notes: candidate.notes,
    }))
}

#[tauri::command]
pub async fn install_update(app: AppHandle, version: String) -> Result<(), String> {
    let requested_version =
        Version::parse(&version).map_err(|_| "The update version is invalid.".to_string())?;
    let current_version = current_version()?;
    let candidate = fetch_candidate(current_version)
        .await?
        .filter(|candidate| candidate.version == requested_version)
        .ok_or_else(|| "No matching newer release is available.".to_string())?;
    let installer = download_update(&candidate).await?;

    #[cfg(windows)]
    {
        if let Err(error) = Command::new(&installer).spawn() {
            remove_installer(&installer);
            return Err(format!("Could not start the Windows installer: {error}"));
        }
        app.exit(0);
        Ok(())
    }

    #[cfg(not(windows))]
    {
        remove_installer(&installer);
        let _ = app;
        Err("In-app installation is currently supported only on Windows.".to_string())
    }
}

fn current_version() -> Result<Version, String> {
    Version::parse(CURRENT_VERSION).map_err(|error| format!("Invalid app version: {error}"))
}

async fn fetch_candidate(current: Version) -> Result<Option<UpdateCandidate>, String> {
    let client = Client::builder()
        .user_agent(format!("Wilma-Desktop/{CURRENT_VERSION}"))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| format!("Could not configure update check: {error}"))?;
    let response = client
        .get(RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|error| format!("Could not check GitHub releases: {error}"))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let response = response
        .error_for_status()
        .map_err(|error| format!("GitHub release check failed: {error}"))?;
    if response
        .content_length()
        .is_some_and(|length| length > 2 * 1024 * 1024)
    {
        return Err("GitHub returned an unexpectedly large release record.".to_string());
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("Could not read GitHub release data: {error}"))?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("GitHub returned an unexpectedly large release record.".to_string());
    }
    let release: GitHubRelease = serde_json::from_slice(&bytes)
        .map_err(|error| format!("GitHub returned invalid release data: {error}"))?;
    select_candidate(release, current)
}

fn select_candidate(
    release: GitHubRelease,
    current: Version,
) -> Result<Option<UpdateCandidate>, String> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let version = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name);
    let Ok(version) = Version::parse(version) else {
        return Ok(None);
    };
    if version <= current || !version.pre.is_empty() {
        return Ok(None);
    }

    let expected_assets = [
        format!("WilmaDesktop-{version}-x64-setup.exe"),
        format!("Wilma.Desktop_{version}_x64-setup.exe"),
        format!("Wilma Desktop_{version}_x64-setup.exe"),
    ];
    let Some(asset) = release
        .assets
        .into_iter()
        .find(|asset| expected_assets.iter().any(|name| asset.name == *name))
    else {
        return Ok(None);
    };
    if asset.size == 0 || asset.size > MAX_UPDATE_SIZE {
        return Err("The release installer has an invalid or excessive size.".to_string());
    }
    let sha256 = parse_sha256_digest(asset.digest.as_deref().ok_or_else(|| {
        "GitHub did not provide a SHA-256 digest; refusing to run this installer.".to_string()
    })?)?;
    let asset_url =
        Url::parse(&asset.browser_download_url).map_err(|_| "Invalid update URL.".to_string())?;
    if asset_url.scheme() != "https"
        || asset_url.host_str() != Some("github.com")
        || !asset_url.as_str().starts_with(DOWNLOADS_BASE)
    {
        return Err("The release contains an unexpected installer URL.".to_string());
    }

    Ok(Some(UpdateCandidate {
        version,
        notes: release.body,
        asset_url,
        asset_size: asset.size,
        sha256,
    }))
}

fn parse_sha256_digest(value: &str) -> Result<[u8; 32], String> {
    let hex = value
        .strip_prefix("sha256:")
        .ok_or_else(|| "GitHub provided an invalid installer digest.".to_string())?;
    if hex.len() != 64 {
        return Err("GitHub provided an invalid installer digest.".to_string());
    }
    let mut digest = [0; 32];
    for (index, pair) in hex.as_bytes().chunks_exact(2).enumerate() {
        let pair = std::str::from_utf8(pair)
            .map_err(|_| "GitHub provided an invalid installer digest.".to_string())?;
        digest[index] = u8::from_str_radix(pair, 16)
            .map_err(|_| "GitHub provided an invalid installer digest.".to_string())?;
    }
    Ok(digest)
}

async fn download_update(candidate: &UpdateCandidate) -> Result<PathBuf, String> {
    let client = Client::builder()
        .user_agent(format!("Wilma-Desktop/{CURRENT_VERSION}"))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            if download_host_allowed(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("unexpected redirect host")
            }
        }))
        .build()
        .map_err(|error| format!("Could not configure installer download: {error}"))?;
    let response = client
        .get(candidate.asset_url.clone())
        .send()
        .await
        .map_err(|error| format!("Could not download the update: {error}"))?;
    let response = response
        .error_for_status()
        .map_err(|error| format!("Installer download failed: {error}"))?;
    if response
        .content_length()
        .is_some_and(|length| length != candidate.asset_size)
    {
        return Err("Installer download size did not match GitHub metadata.".to_string());
    }
    if !download_host_allowed(response.url()) {
        return Err("Installer download redirected to an unexpected host.".to_string());
    }

    let installer = std::env::temp_dir().join(format!(
        "{TEMP_INSTALLER_PREFIX}{}-{}-{}.exe",
        candidate.version,
        std::process::id(),
        UPDATE_NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = write_and_verify(response, candidate, &installer).await;
    if let Err(error) = result {
        remove_installer(&installer);
        return Err(error);
    }
    Ok(installer)
}

fn download_host_allowed(url: &Url) -> bool {
    if url.scheme() != "https" {
        return false;
    }
    match url.host_str() {
        Some("github.com") | Some("githubusercontent.com") => true,
        Some(host) => host.ends_with(".githubusercontent.com"),
        None => false,
    }
}

async fn write_and_verify(
    response: reqwest::Response,
    candidate: &UpdateCandidate,
    destination: &Path,
) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .await
        .map_err(|error| format!("Could not stage the installer: {error}"))?;
    let mut stream = response.bytes_stream();
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk =
            chunk.map_err(|error| format!("Installer download was interrupted: {error}"))?;
        total = total
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| "Installer download size overflowed.".to_string())?;
        if total > candidate.asset_size || total > MAX_UPDATE_SIZE {
            return Err("Installer download exceeded the expected size.".to_string());
        }
        hasher.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|error| format!("Could not write the installer: {error}"))?;
    }
    file.flush()
        .await
        .map_err(|error| format!("Could not finish staging the installer: {error}"))?;
    if total != candidate.asset_size || hasher.finalize().as_slice() != candidate.sha256 {
        return Err("Installer failed its GitHub SHA-256 integrity check.".to_string());
    }
    Ok(())
}

fn remove_installer(path: &Path) {
    if let Err(error) = std::fs::remove_file(path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!("Could not remove temporary installer: {error}");
        }
    }
}

pub fn cleanup_stale_installers() {
    cleanup_stale_installers_in(&std::env::temp_dir());
}

fn cleanup_stale_installers_in(temp_directory: &Path) {
    let entries = match std::fs::read_dir(&temp_directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            eprintln!("Could not inspect stale temporary installers: {error}");
            return;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!("Could not inspect a temporary directory entry: {error}");
                continue;
            }
        };
        let is_regular_file = match entry.file_type() {
            Ok(file_type) => file_type.is_file(),
            Err(error) => {
                eprintln!("Could not inspect a temporary directory entry: {error}");
                continue;
            }
        };
        if !is_regular_file || !is_generated_installer_name(&entry.file_name()) {
            continue;
        }
        if let Err(error) = std::fs::remove_file(entry.path()) {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("Could not remove stale temporary installer: {error}");
            }
        }
    }
}

fn is_generated_installer_name(name: &std::ffi::OsStr) -> bool {
    let Some(stem) = name
        .to_str()
        .and_then(|name| name.strip_prefix(TEMP_INSTALLER_PREFIX))
        .and_then(|name| name.strip_suffix(".exe"))
    else {
        return false;
    };
    let Some((version_and_pid, nonce)) = stem.rsplit_once('-') else {
        return false;
    };
    let Some((version, process_id)) = version_and_pid.rsplit_once('-') else {
        return false;
    };

    Version::parse(version).is_ok()
        && !process_id.is_empty()
        && process_id
            .chars()
            .all(|character| character.is_ascii_digit())
        && !nonce.is_empty()
        && nonce.chars().all(|character| character.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str, digest: Option<String>) -> GitHubRelease {
        GitHubRelease {
            tag_name: format!("v{version}"),
            draft: false,
            prerelease: false,
            body: Some("Release notes".to_string()),
            assets: vec![GitHubAsset {
                name: format!("WilmaDesktop-{version}-x64-setup.exe"),
                browser_download_url: format!("{DOWNLOADS_BASE}v{version}/installer.exe"),
                size: 1024,
                digest,
            }],
        }
    }

    #[test]
    fn selects_only_new_stable_windows_installer_with_digest() {
        let candidate = select_candidate(
            release("0.2.0", Some(format!("sha256:{}", "a".repeat(64)))),
            Version::parse("0.1.0").expect("current version"),
        )
        .expect("select release")
        .expect("new release");

        assert_eq!(candidate.version, Version::parse("0.2.0").expect("version"));
        assert_eq!(candidate.asset_size, 1024);
    }

    #[test]
    fn selects_existing_legacy_installer_name() {
        let mut release = release("0.2.0", Some(format!("sha256:{}", "a".repeat(64))));
        release.assets[0].name = "Wilma.Desktop_0.2.0_x64-setup.exe".to_string();

        let candidate =
            select_candidate(release, Version::parse("0.1.0").expect("current version"))
                .expect("select release")
                .expect("legacy release");

        assert_eq!(candidate.version, Version::parse("0.2.0").expect("version"));
    }

    #[test]
    fn rejects_release_without_github_sha256_digest() {
        let result = select_candidate(
            release("0.2.0", None),
            Version::parse("0.1.0").expect("current version"),
        );

        assert!(result.is_err());
    }

    #[test]
    fn does_not_select_old_prerelease_or_untrusted_installer_urls() {
        let current = Version::parse("0.1.0").expect("current version");
        assert!(select_candidate(release("0.1.0", None), current.clone())
            .expect("same version")
            .is_none());
        let mut prerelease = release("0.2.0", None);
        prerelease.prerelease = true;
        assert!(select_candidate(prerelease, current.clone())
            .expect("prerelease")
            .is_none());
        let mut untrusted = release("0.2.0", Some(format!("sha256:{}", "a".repeat(64))));
        untrusted.assets[0].browser_download_url = "https://example.com/installer.exe".to_string();
        assert!(select_candidate(untrusted, current).is_err());
    }

    #[test]
    fn accepts_sha256_digest_only() {
        assert_eq!(
            parse_sha256_digest(&format!("sha256:{}", "A".repeat(64))).expect("digest")[0],
            0xaa
        );
        assert!(parse_sha256_digest("sha1:abcd").is_err());
        assert!(parse_sha256_digest(&format!("sha256:{}", "z".repeat(64))).is_err());
    }

    #[test]
    fn startup_cleanup_removes_generated_temp_installers_only() {
        let temp_directory = std::env::temp_dir().join(format!(
            "wilma-updater-cleanup-{}-{}",
            std::process::id(),
            UPDATE_NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&temp_directory).expect("create test temp directory");
        let installer = temp_directory.join(format!("{TEMP_INSTALLER_PREFIX}1.0.1-123-0.exe"));
        let unrelated = temp_directory.join("unrelated-installer.exe");
        let malformed = temp_directory.join(format!("{TEMP_INSTALLER_PREFIX}not-an-installer.exe"));
        std::fs::write(&installer, b"installer").expect("write test installer");
        std::fs::write(&unrelated, b"keep").expect("write unrelated test file");
        std::fs::write(&malformed, b"keep").expect("write malformed test file");

        cleanup_stale_installers_in(&temp_directory);

        assert!(!installer.exists());
        assert!(unrelated.exists());
        assert!(malformed.exists());
        std::fs::remove_dir_all(temp_directory).expect("remove test temp directory");
    }
}
