//! Проверка обновлений по GitHub-релизам репозитория.
//!
//! Публичный репозиторий проверяется без токена. Для приватного нужен
//! Personal Access Token с доступом к репозиторию — он хранится в секретах
//! под именем "github_token" или в переменной окружения OZVYX_GITHUB_TOKEN.

use std::io::Read;
use std::sync::{Arc, Mutex};

use crate::storage::{Secret, Settings};

pub const REPO: &str = "mixailneAI/OzvyxBrowser";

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
}
