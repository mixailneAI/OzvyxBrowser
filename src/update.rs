//! Проверка обновлений по GitHub-релизам репозитория.
//!
//! Публичный репозиторий проверяется без токена. Для приватного нужен
//! Personal Access Token с доступом к репозиторию — он хранится в секретах
//! под именем "github_token" или в переменной окружения OZVYX_GITHUB_TOKEN.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use crate::storage::{Secret, Settings};

pub const REPO: &str = "mixailneAI/OzvyxBrowser";

const INSTALLER_ROOT: &str =
    "https://raw.githubusercontent.com/mixailneAI/OzvyxBrowser/main/installers/";
const MAX_INSTALLER_BYTES: u64 = 100 * 1024 * 1024;
const MAX_CHECKSUM_BYTES: usize = 64 * 1024;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub notes: String,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn is_release_url(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    url.scheme() == "https"
        && url.host_str() == Some("github.com")
        && url.path().starts_with("/mixailneAI/OzvyxBrowser/releases/")
}

fn normalize_tag(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).to_string()
}

fn parse_version(value: &str) -> Option<Vec<u64>> {
    let value = normalize_tag(value);
    if value.is_empty() || value.contains('-') || value.contains('+') {
        return None;
    }
    let mut parts = Vec::new();
    for part in value.split('.') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts.push(part.parse().ok()?);
    }
    if parts.is_empty() { None } else { Some(parts) }
}

pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    let (Some(candidate), Some(current)) = (parse_version(candidate), parse_version(current))
    else {
        return false;
    };
    let len = candidate.len().max(current.len());
    for index in 0..len {
        let candidate_part = candidate.get(index).copied().unwrap_or(0);
        let current_part = current.get(index).copied().unwrap_or(0);
        if candidate_part != current_part {
            return candidate_part > current_part;
        }
    }
    false
}

fn read_body(response: ureq::Response, limit: usize) -> Option<String> {
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > limit {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub fn check(token: Option<&str>) -> Option<UpdateInfo> {
    let url = format!("https://api.github.com/repos/{}/releases/latest", REPO);
    let url = crate::engine::resolve_fetch_url(&url).ok()?;
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .resolver(crate::engine::resolve_socket_addrs)
        .timeout(std::time::Duration::from_secs(10))
        .build();
    let mut req = agent
        .get(&url)
        .set("User-Agent", "OzvyxBrowser")
        .set("Accept", "application/vnd.github+json");
    if let Some(t) = token
        && !t.is_empty()
    {
        req = req.set("Authorization", &format!("Bearer {}", t));
    }
    let response = req.call().ok()?;
    let body = read_body(response, 1_000_000)?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let tag = v["tag_name"].as_str()?;
    let version = normalize_tag(tag);
    if !is_newer_version(&version, current_version()) {
        return None;
    }
    Some(UpdateInfo {
        version,
        url: v["html_url"]
            .as_str()
            .filter(|value| is_release_url(value))
            .unwrap_or("")
            .to_string(),
        notes: v["body"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(2000)
            .collect(),
    })
}

pub fn install_supported() -> bool {
    cfg!(windows)
}

fn installer_extension() -> Option<&'static str> {
    if cfg!(windows) { Some("exe") } else { None }
}

fn installer_file_name(version: &str, extension: &str) -> Option<String> {
    let version = normalize_tag(version);
    if version.len() > 64 || parse_version(&version).is_none() {
        return None;
    }
    Some(format!("OzvyxBrowser-Setup-{version}.{extension}"))
}

fn project_raw_url(file_name: &str) -> Option<String> {
    if file_name.is_empty()
        || file_name
            .chars()
            .any(|character| matches!(character, '/' | '\\' | '?' | '#'))
    {
        return None;
    }
    let url = format!("{INSTALLER_ROOT}{file_name}");
    let parsed = url::Url::parse(&url).ok()?;
    let expected_path = format!("/mixailneAI/OzvyxBrowser/main/installers/{file_name}");
    if parsed.scheme() == "https"
        && parsed.host_str() == Some("raw.githubusercontent.com")
        && parsed.path() == expected_path.as_str()
    {
        Some(url)
    } else {
        None
    }
}

fn parse_checksum(manifest: &str, file_name: &str) -> Option<String> {
    manifest.lines().find_map(|line| {
        let mut parts = line.trim().split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name != file_name
            || hash.len() != 64
            || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        Some(hash.to_ascii_lowercase())
    })
}

fn encode_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut output, "{:02x}", byte);
    }
    output
}

fn update_agent(timeout: std::time::Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .resolver(crate::engine::resolve_socket_addrs)
        .timeout(timeout)
        .build()
}

fn fetch_text(url: &str, limit: usize) -> Result<String, String> {
    let url = crate::engine::resolve_fetch_url(url).map_err(|_| "download_failed".to_string())?;
    let response = update_agent(std::time::Duration::from_secs(30))
        .get(&url)
        .set("User-Agent", "OzvyxBrowser")
        .set("Accept", "text/plain")
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(404, _) => "checksum_not_published".to_string(),
            _ => "download_failed".to_string(),
        })?;
    read_body(response, limit).ok_or_else(|| "download_failed".to_string())
}

fn download_verified(url: &str, expected_hash: &str, extension: &str) -> Result<PathBuf, String> {
    let url = crate::engine::resolve_fetch_url(url).map_err(|_| "download_failed".to_string())?;
    let response = update_agent(std::time::Duration::from_secs(60))
        .get(&url)
        .set("User-Agent", "OzvyxBrowser")
        .set("Accept", "application/octet-stream")
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(404, _) => "installer_not_published".to_string(),
            _ => "download_failed".to_string(),
        })?;
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "ozvyx-update-{}-{}.{}",
        std::process::id(),
        counter,
        extension
    ));
    let partial = path.with_extension(format!("{extension}.part"));
    let result = (|| -> Result<(), String> {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&partial)
            .map_err(|_| "download_failed".to_string())?;
        let mut reader = response.into_reader();
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let count = reader
                .read(&mut buffer)
                .map_err(|_| "download_failed".to_string())?;
            if count == 0 {
                break;
            }
            total = total.saturating_add(count as u64);
            if total > MAX_INSTALLER_BYTES {
                return Err("download_too_large".to_string());
            }
            file.write_all(&buffer[..count])
                .map_err(|_| "download_failed".to_string())?;
            hasher.update(&buffer[..count]);
        }
        file.flush().map_err(|_| "download_failed".to_string())?;
        drop(file);
        let actual = encode_hex(&hasher.finalize());
        if actual != expected_hash {
            return Err("checksum_mismatch".to_string());
        }
        std::fs::rename(&partial, &path).map_err(|_| "download_failed".to_string())?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
        let _ = std::fs::remove_file(&path);
    }
    result.map(|_| path)
}

#[cfg(windows)]
fn launch_installer(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const SCRIPT: &str = "& { $p = $env:OZVYX_UPDATE_PATH; try { Start-Process -FilePath $p -ArgumentList '/VERYSILENT' -Wait -ErrorAction Stop } catch {} for ($i = 0; $i -lt 12; $i++) { if (-not (Test-Path -LiteralPath $p)) { break } try { Remove-Item -LiteralPath $p -Force -ErrorAction Stop; break } catch { Start-Sleep -Seconds 5 } } }";
    Command::new("powershell.exe")
        .arg("-NoProfile")
        .arg("-WindowStyle")
        .arg("Hidden")
        .arg("-Command")
        .arg(SCRIPT)
        .env("OZVYX_UPDATE_PATH", path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0000_0008)
        .spawn()
        .map(|_| ())
        .map_err(|_| "launch_failed".to_string())
}

#[cfg(not(windows))]
fn launch_installer(_path: &Path) -> Result<(), String> {
    Err("unsupported_platform".to_string())
}

pub fn install(info: &Option<UpdateInfo>, requested_version: &str) -> Result<String, String> {
    let info = info
        .as_ref()
        .ok_or_else(|| "update_not_available".to_string())?;
    if requested_version.len() > 64 {
        return Err("invalid_version".to_string());
    }
    let requested_version = normalize_tag(requested_version);
    if info.version != requested_version || !is_newer_version(&info.version, current_version()) {
        return Err("update_not_available".to_string());
    }
    let extension = installer_extension().ok_or_else(|| "unsupported_platform".to_string())?;
    let file_name = installer_file_name(&info.version, extension)
        .ok_or_else(|| "invalid_version".to_string())?;
    let checksum_name = installer_file_name(&info.version, "sha256")
        .ok_or_else(|| "invalid_version".to_string())?;
    let file_url =
        project_raw_url(&file_name).ok_or_else(|| "invalid_installer_url".to_string())?;
    let checksum_url =
        project_raw_url(&checksum_name).ok_or_else(|| "invalid_installer_url".to_string())?;
    let file_url = format!("{}?v={}", file_url, info.version);
    let checksum_url = format!("{}?v={}", checksum_url, info.version);
    let manifest = fetch_text(&checksum_url, MAX_CHECKSUM_BYTES)?;
    let expected_hash = parse_checksum(&manifest, &file_name)
        .ok_or_else(|| "checksum_not_published".to_string())?;
    let path = download_verified(&file_url, &expected_hash, extension)?;
    if let Err(error) = launch_installer(&path) {
        let _ = std::fs::remove_file(&path);
        return Err(error);
    }
    Ok(info.version.clone())
}

fn resolve_token(secrets: &Arc<Mutex<Vec<Secret>>>) -> Option<String> {
    if let Ok(token) = std::env::var("OZVYX_GITHUB_TOKEN")
        && !token.is_empty()
    {
        return Some(token);
    }
    let secrets = secrets.lock().ok()?;
    secrets
        .iter()
        .find(|s| s.name == "github_token")
        .map(|s| s.value.clone())
}

/// Фоновая проверка через несколько секунд после запуска браузера.
pub fn start_background_check(
    settings: Arc<Mutex<Settings>>,
    secrets: Arc<Mutex<Vec<Secret>>>,
    out: Arc<Mutex<Option<UpdateInfo>>>,
) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(3));
        let enabled = settings
            .lock()
            .map(|settings| settings.check_updates)
            .unwrap_or(false);
        if !enabled {
            return;
        }
        let token = resolve_token(&secrets);
        if let Some(info) = check(token.as_deref())
            && let Ok(mut out) = out.lock()
        {
            *out = Some(info);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_newer_numeric_versions_are_offered() {
        assert!(is_newer_version("v1.0.1", "1.0.0"));
        assert!(is_newer_version("2.0", "1.9.9"));
        assert!(!is_newer_version("v0.2.0", "1.0.0"));
        assert!(!is_newer_version("1.0.0", "1.0.0"));
        assert!(!is_newer_version("not-a-version", "1.0.0"));
        assert!(!is_newer_version("1.0.1-beta", "1.0.0"));
    }

    #[test]
    fn release_links_are_restricted_to_the_project() {
        assert!(is_release_url(
            "https://github.com/mixailneAI/OzvyxBrowser/releases/tag/v1.0.1"
        ));
        assert!(!is_release_url(
            "http://github.com/mixailneAI/OzvyxBrowser/releases/tag/v1.0.1"
        ));
        assert!(!is_release_url(
            "https://example.com/mixailneAI/OzvyxBrowser/releases/tag/v1.0.1"
        ));
        assert!(!is_release_url(
            "https://github.com/other/repository/releases/tag/v1.0.1"
        ));
        assert!(!is_release_url("javascript:alert(1)"));
    }

    #[test]
    fn installer_names_are_safe_and_versioned() {
        assert_eq!(
            installer_file_name("1.0.1", "exe").as_deref(),
            Some("OzvyxBrowser-Setup-1.0.1.exe")
        );
        assert_eq!(
            installer_file_name("v1.0.1", "sha256").as_deref(),
            Some("OzvyxBrowser-Setup-1.0.1.sha256")
        );
        for invalid in ["", "../1.0.1", "1.0.1-beta", "1.0.1/../x", "1.0.1?"] {
            assert!(installer_file_name(invalid, "exe").is_none());
        }
    }

    #[test]
    fn checksum_manifest_selects_matching_file() {
        let first = "a".repeat(64);
        let second = "B".repeat(64);
        let manifest = format!(
            "{}  OzvyxBrowser-Setup-1.0.1.deb\n{} *OzvyxBrowser-Setup-1.0.1.exe\n",
            first, second
        );
        let expected = second.to_ascii_lowercase();
        assert_eq!(
            parse_checksum(&manifest, "OzvyxBrowser-Setup-1.0.1.exe").as_deref(),
            Some(expected.as_str())
        );
        assert!(parse_checksum(&manifest, "OzvyxBrowser-Setup-1.0.1.pkg").is_none());
        assert!(
            parse_checksum(
                "invalid  OzvyxBrowser-Setup-1.0.1.exe",
                "OzvyxBrowser-Setup-1.0.1.exe"
            )
            .is_none()
        );
    }

    #[test]
    fn installer_urls_reject_path_traversal() {
        let name = "OzvyxBrowser-Setup-1.0.1.exe";
        assert_eq!(
            project_raw_url(name).as_deref(),
            Some(
                "https://raw.githubusercontent.com/mixailneAI/OzvyxBrowser/main/installers/OzvyxBrowser-Setup-1.0.1.exe"
            )
        );
        assert!(project_raw_url("../secret.exe").is_none());
        assert!(project_raw_url("https://example.com/secret.exe").is_none());
    }
}
