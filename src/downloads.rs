use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::html::percent_decode;

const MAX_ITEMS: usize = 100;
const MAX_PENDING_DOWNLOADS: usize = 8;
const MAX_NAME_BYTES: usize = 180;
const MAX_DATA_URL_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadStatus {
    InProgress,
    Completed,
    Failed,
}

impl DownloadStatus {
    fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone)]
struct DownloadItem {
    id: u64,
    url: String,
    name: String,
    path: PathBuf,
    staging_path: PathBuf,
    staging_directory: PathBuf,
    status: DownloadStatus,
    created_at: u64,
    finished_at: Option<u64>,
    error: Option<String>,
}

pub struct DownloadManager {
    items: Vec<DownloadItem>,
    next_id: u64,
    directory: PathBuf,
    generation: u64,
}

pub fn download_directory() -> PathBuf {
    if let Some(directory) = std::env::var_os("OZVYX_DOWNLOAD_DIR")
        && !directory.is_empty()
    {
        return PathBuf::from(directory);
    }

    #[cfg(windows)]
    if let Some(base) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(base).join("Downloads");
    }

    #[cfg(not(windows))]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join("Downloads");
    }

    std::env::temp_dir().join("OzvyxBrowser-Downloads")
}

impl DownloadManager {
    pub fn new() -> Self {
        Self::with_directory(download_directory())
    }

    pub fn with_directory(directory: PathBuf) -> Self {
        let directory = if directory.is_absolute() {
            directory
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| std::env::temp_dir())
                .join(directory)
        };
        Self {
            items: Vec::new(),
            next_id: 1,
            directory,
            generation: 0,
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[cfg(test)]
    pub fn started(&mut self, url: &str, destination: &mut PathBuf) -> bool {
        let generation = self.generation;
        self.started_for_generation(generation, url, destination)
    }

    pub fn started_for_generation(
        &mut self,
        generation: u64,
        url: &str,
        destination: &mut PathBuf,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        if !valid_download_url(url) {
            self.record_failure(url, destination, "invalid_url");
            return false;
        }
        #[cfg(target_os = "macos")]
        if self
            .items
            .iter()
            .any(|item| item.status == DownloadStatus::InProgress && item.url == url)
        {
            self.record_failure(url, destination, "download_conflict");
            return false;
        }
        let pending = self
            .items
            .iter()
            .filter(|item| item.status == DownloadStatus::InProgress)
            .count();
        if pending >= MAX_PENDING_DOWNLOADS {
            self.record_failure(url, destination, "download_limit");
            return false;
        }
        if std::fs::create_dir_all(&self.directory).is_err() {
            self.record_failure(url, destination, "download_failed");
            return false;
        }
        let name = sanitize_file_name(&suggested_file_name(destination, url));
        let Some(staging_directory) = create_staging_directory(&self.directory) else {
            self.record_failure(url, destination, "download_failed");
            return false;
        };
        let staging_path = staging_directory.join(&name);
        let path = unique_path(&self.directory, &name);
        *destination = staging_path.clone();
        self.push_item(DownloadItem {
            id: 0,
            url: url.to_string(),
            name,
            path,
            staging_path,
            staging_directory,
            status: DownloadStatus::InProgress,
            created_at: timestamp(),
            finished_at: None,
            error: None,
        });
        true
    }

    #[cfg(test)]
    pub fn completed(&mut self, url: &str, path: Option<PathBuf>, success: bool) {
        let generation = self.generation;
        self.completed_for_generation(generation, url, path, success);
    }

    pub fn completed_for_generation(
        &mut self,
        generation: u64,
        url: &str,
        path: Option<PathBuf>,
        success: bool,
    ) {
        if generation != self.generation {
            return;
        }
        let (index, callback_path) = match path {
            Some(path) if !path.as_os_str().is_empty() => {
                let index = self.items.iter().rposition(|item| {
                    item.status == DownloadStatus::InProgress
                        && item.url == url
                        && item.staging_path.as_path() == path.as_path()
                });
                let Some(index) = index else {
                    return;
                };
                (index, path)
            }
            _ => {
                #[cfg(target_os = "macos")]
                {
                    let mut matches = self.items.iter().enumerate().filter(|(_, item)| {
                        item.status == DownloadStatus::InProgress && item.url == url
                    });
                    let Some((index, item)) = matches.next() else {
                        return;
                    };
                    if matches.next().is_some() {
                        return;
                    }
                    (index, item.staging_path.clone())
                }
                #[cfg(not(target_os = "macos"))]
                {
                    return;
                }
            }
        };

        let staging_path = self.items[index].staging_path.clone();
        let staging_directory = self.items[index].staging_directory.clone();
        let final_path = self.items[index].path.clone();
        let valid_source = success
            && path_is_inside(&staging_directory, &callback_path)
            && callback_path == staging_path;
        let valid_destination =
            final_path.starts_with(&self.directory) && path_is_available(&final_path);
        if !success {
            fail_download(
                &mut self.items[index],
                &staging_directory,
                "download_failed",
            );
            return;
        }
        if !valid_source || !valid_destination {
            fail_download(&mut self.items[index], &staging_directory, "invalid_path");
            return;
        }
        if std::fs::hard_link(&callback_path, &final_path).is_err() {
            fail_download(
                &mut self.items[index],
                &staging_directory,
                "download_failed",
            );
            return;
        }

        let _ = std::fs::remove_file(&callback_path);
        let _ = std::fs::remove_dir(&staging_directory);
        let item = &mut self.items[index];
        item.status = DownloadStatus::Completed;
        item.path = final_path;
        item.staging_path.clear();
        item.staging_directory.clear();
        item.finished_at = Some(timestamp());
        item.error = None;
        if let Some(name) = item.path.file_name().and_then(|name| name.to_str()) {
            item.name = sanitize_file_name(name);
        }
    }

    pub fn clear_finished(&mut self) {
        self.items
            .retain(|item| item.status == DownloadStatus::InProgress);
    }

    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        for item in &self.items {
            cleanup_staging(&item.staging_directory);
        }
        self.items.clear();
        self.next_id = 1;
    }

    pub fn path_for_id(&self, id: u64) -> Option<PathBuf> {
        let item = self
            .items
            .iter()
            .find(|item| item.id == id && item.status == DownloadStatus::Completed)?;
        if item.path.as_os_str().is_empty() {
            return None;
        }
        let directory = std::fs::canonicalize(&self.directory).ok()?;
        let path = std::fs::canonicalize(&item.path).ok()?;
        if path.starts_with(directory) && path.is_file() {
            Some(path)
        } else {
            None
        }
    }

    pub fn to_json(&self) -> String {
        let items: Vec<serde_json::Value> = self
            .items
            .iter()
            .rev()
            .map(|item| {
                serde_json::json!({
                    "id": item.id,
                    "url": item.url.clone(),
                    "name": item.name.clone(),
                    "path": if item.status == DownloadStatus::Failed {
                        String::new()
                    } else {
                        item.path.to_string_lossy().to_string()
                    },
                    "status": item.status.as_str(),
                    "created_at": item.created_at,
                    "finished_at": item.finished_at,
                    "error": item.error.clone(),
                })
            })
            .collect();
        serde_json::json!({
            "items": items,
            "directory": self.directory.to_string_lossy().to_string(),
        })
        .to_string()
    }

    fn push_item(&mut self, mut item: DownloadItem) {
        item.id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.items.push(item);
        if self.items.len() > MAX_ITEMS
            && let Some(position) = self
                .items
                .iter()
                .position(|item| item.status != DownloadStatus::InProgress)
        {
            let removed = self.items.remove(position);
            cleanup_staging(&removed.staging_directory);
        }
    }

    fn record_failure(&mut self, url: &str, destination: &Path, error: &str) {
        let now = timestamp();
        self.push_item(DownloadItem {
            id: 0,
            url: url.to_string(),
            name: sanitize_file_name(&suggested_file_name(destination, url)),
            path: PathBuf::new(),
            staging_path: PathBuf::new(),
            staging_directory: PathBuf::new(),
            status: DownloadStatus::Failed,
            created_at: now,
            finished_at: Some(now),
            error: Some(error.to_string()),
        });
    }
}

impl Drop for DownloadManager {
    fn drop(&mut self) {
        for item in &self.items {
            cleanup_staging(&item.staging_directory);
        }
    }
}

fn valid_download_url(value: &str) -> bool {
    if value.is_empty() || value.chars().any(char::is_control) {
        return false;
    }
    let Ok(parsed) = url::Url::parse(value) else {
        return false;
    };
    match parsed.scheme() {
        "blob" => true,
        "data" => value.len() <= MAX_DATA_URL_BYTES,
        "http" | "https" => !crate::engine::is_local_api(value),
        _ => false,
    }
}

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn suggested_file_name(destination: &Path, url: &str) -> String {
    destination
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .or_else(|| file_name_from_url(url))
        .unwrap_or_else(|| "download".to_string())
}

fn file_name_from_url(value: &str) -> Option<String> {
    let url = url::Url::parse(value).ok()?;
    let name = url.path_segments()?.next_back()?;
    if name.is_empty() {
        None
    } else {
        Some(percent_decode(name))
    }
}

fn sanitize_file_name(value: &str) -> String {
    let replaced: String = value
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    let mut name = replaced
        .trim()
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' '])
        .to_string();
    if name.is_empty() {
        name = "download".to_string();
    }
    if name.len() > MAX_NAME_BYTES {
        let mut end = MAX_NAME_BYTES;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
    }
    const RESERVED: [&str; 30] = [
        "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
        "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
        "LPT8", "LPT9", "COM¹", "COM²", "COM³", "LPT¹", "LPT²", "LPT³",
    ];
    let base = name.split('.').next().unwrap_or("");
    if RESERVED
        .iter()
        .any(|reserved| base.eq_ignore_ascii_case(reserved))
    {
        name = format!("_{name}");
    }
    name
}

fn create_staging_directory(directory: &Path) -> Option<PathBuf> {
    for _ in 0..8 {
        let path = directory.join(format!(".ozvyx-staging-{}", crate::random::token()));
        match std::fs::create_dir(&path) {
            Ok(()) => {
                #[cfg(unix)]
                let protection = {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
                };
                #[cfg(windows)]
                let protection = crate::storage::protect_windows_file(&path);
                #[cfg(not(any(unix, windows)))]
                let protection: std::io::Result<()> = Ok(());
                if protection.is_err() {
                    let _ = std::fs::remove_dir_all(&path);
                    return None;
                }
                return Some(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

fn cleanup_staging(path: &Path) {
    if !path.as_os_str().is_empty() {
        let _ = std::fs::remove_dir_all(path);
    }
}

fn fail_download(item: &mut DownloadItem, staging_directory: &Path, error: &str) {
    cleanup_staging(staging_directory);
    item.status = DownloadStatus::Failed;
    item.finished_at = Some(timestamp());
    item.error = Some(error.to_string());
    item.path.clear();
    item.staging_path.clear();
    item.staging_directory.clear();
}

fn path_is_inside(directory: &Path, path: &Path) -> bool {
    if !path.starts_with(directory) {
        return false;
    }
    let (Ok(directory), Ok(path)) = (
        std::fs::canonicalize(directory),
        std::fs::canonicalize(path),
    ) else {
        return false;
    };
    path.starts_with(directory) && path.is_file()
}

fn path_is_available(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(_) => false,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    }
}

fn unique_path(directory: &Path, name: &str) -> PathBuf {
    let candidate = directory.join(name);
    if path_is_available(&candidate) {
        return candidate;
    }

    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name);
    let extension = path.extension().and_then(|extension| extension.to_str());
    for counter in 1.. {
        let file_name = match extension {
            Some(extension) => format!("{stem} ({counter}).{extension}"),
            None => format!("{stem} ({counter})"),
        };
        let candidate = directory.join(file_name);
        if path_is_available(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

pub fn attach_download_handlers<'a>(
    builder: wry::WebViewBuilder<'a>,
    downloads: Arc<Mutex<DownloadManager>>,
) -> wry::WebViewBuilder<'a> {
    let generation = downloads.lock().ok().map(|manager| manager.generation());
    let started = Arc::clone(&downloads);
    let completed = Arc::clone(&downloads);
    builder
        .with_download_started_handler(move |url, destination| {
            let Some(generation) = generation else {
                return false;
            };
            match started.lock() {
                Ok(mut manager) => manager.started_for_generation(generation, &url, destination),
                Err(_) => false,
            }
        })
        .with_download_completed_handler(move |url, path, success| {
            let Some(generation) = generation else {
                return;
            };
            if let Ok(mut manager) = completed.lock() {
                manager.completed_for_generation(generation, &url, path, success);
            }
        })
}

pub fn open_folder(path: &Path) -> Result<(), String> {
    let folder = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    #[cfg(windows)]
    let result = std::process::Command::new("explorer.exe")
        .arg(folder)
        .spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(folder).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(folder).spawn();
    #[cfg(not(any(windows, unix)))]
    let result = Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "unsupported platform",
    ));
    result.map(|_| ()).map_err(|_| "open_failed".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_directory(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("ozvyx-downloads-{name}-{}", std::process::id()))
    }

    #[test]
    fn file_names_cannot_escape_the_download_directory() {
        for value in [
            "../secret.txt",
            "..\\secret.txt",
            "/etc/passwd",
            "CON",
            "CONIN$",
            "COM¹",
            "LPT³",
        ] {
            let name = sanitize_file_name(value);
            assert!(!name.contains('/') && !name.contains('\\'));
            assert!(Path::new(&name).components().count() <= 1);
            if matches!(value, "CON" | "CONIN$" | "COM¹" | "LPT³") {
                assert!(name.starts_with('_'));
            }
        }
    }

    #[test]
    fn unique_paths_do_not_overwrite_existing_files() {
        let directory = test_directory("unique");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let first = unique_path(&directory, "file.txt");
        std::fs::write(&first, b"old").unwrap();
        let second = unique_path(&directory, "file.txt");
        assert_ne!(first, second);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn browser_generated_download_urls_are_supported() {
        assert!(valid_download_url("blob:https://example.com/file-id"));
        assert!(valid_download_url("data:text/plain,hello"));
        let oversized = format!("data:text/plain,{}", "x".repeat(MAX_DATA_URL_BYTES));
        assert!(!valid_download_url(&oversized));
        assert!(!valid_download_url("http://127.0.0.1:18765/api/settings"));
        assert!(valid_download_url("http://127.0.0.1:8080/admin"));
        assert!(valid_download_url("http://192.168.1.1/admin"));
        assert!(!valid_download_url("file:///etc/passwd"));
        assert!(!valid_download_url("ozvyx://article/1"));
    }

    #[test]
    fn manager_tracks_download_completion() {
        let directory = test_directory("manager");
        let _ = std::fs::remove_dir_all(&directory);
        let mut manager = DownloadManager::with_directory(directory.clone());
        let mut destination = PathBuf::from("suggested.txt");
        assert!(manager.started("https://8.8.8.8/file.txt", &mut destination));
        assert!(destination.starts_with(&directory));
        let staging_directory = destination.parent().unwrap().to_path_buf();
        std::fs::write(&destination, b"download").unwrap();
        manager.completed("https://8.8.8.8/file.txt", Some(destination.clone()), true);
        assert_eq!(manager.items[0].status, DownloadStatus::Completed);
        assert!(manager.items[0].path.is_file());
        assert!(!staging_directory.exists());
        assert!(manager.path_for_id(manager.items[0].id).is_some());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn completion_cannot_overwrite_an_existing_destination() {
        let directory = test_directory("no-overwrite");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let mut manager = DownloadManager::with_directory(directory.clone());
        let mut destination = PathBuf::from("suggested.txt");
        assert!(manager.started("https://8.8.8.8/file.txt", &mut destination));
        let final_path = manager.items[0].path.clone();
        std::fs::write(&final_path, b"original").unwrap();
        std::fs::write(&destination, b"replacement").unwrap();
        manager.completed("https://8.8.8.8/file.txt", Some(destination), true);
        assert_eq!(manager.items[0].status, DownloadStatus::Failed);
        assert_eq!(std::fs::read(&final_path).unwrap(), b"original");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn failed_downloads_do_not_expose_the_destination() {
        let directory = test_directory("failed");
        let _ = std::fs::remove_dir_all(&directory);
        let mut manager = DownloadManager::with_directory(directory.clone());
        let destination = directory.join("private-name.txt");
        manager.record_failure("https://example.com/file", &destination, "download_failed");
        assert!(manager.items[0].path.as_os_str().is_empty());
        let json: serde_json::Value = serde_json::from_str(&manager.to_json()).unwrap();
        assert_eq!(json["items"][0]["path"].as_str(), Some(""));
        assert!(manager.path_for_id(manager.items[0].id).is_none());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn completion_requires_the_exact_url_and_staging_path() {
        let directory = test_directory("exact-callback");
        let _ = std::fs::remove_dir_all(&directory);
        let mut manager = DownloadManager::with_directory(directory.clone());
        let mut first = PathBuf::from("first.txt");
        let mut second = PathBuf::from("second.txt");
        let first_url = "https://8.8.8.8/first.txt";
        let second_url = "https://8.8.8.8/second.txt";
        assert!(manager.started(first_url, &mut first));
        assert!(manager.started(second_url, &mut second));
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();

        manager.completed("https://8.8.8.8/other.txt", Some(first.clone()), true);
        manager.completed(first_url, Some(second.clone()), true);
        manager.completed(first_url, None, true);
        assert!(
            manager
                .items
                .iter()
                .all(|item| item.status == DownloadStatus::InProgress)
        );

        manager.completed(first_url, Some(first), true);
        assert_eq!(manager.items[0].status, DownloadStatus::Completed);
        assert_eq!(manager.items[1].status, DownloadStatus::InProgress);
        manager.reset();
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn reset_invalidates_callbacks_from_the_previous_webview() {
        let directory = test_directory("generation");
        let _ = std::fs::remove_dir_all(&directory);
        let mut manager = DownloadManager::with_directory(directory.clone());
        let old_generation = manager.generation();
        let mut old_destination = PathBuf::from("old.txt");
        let url = "https://8.8.8.8/file.txt";
        assert!(manager.started(url, &mut old_destination));
        manager.reset();
        assert_ne!(old_generation, manager.generation());

        let mut new_destination = PathBuf::from("new.txt");
        let new_generation = manager.generation();
        assert!(manager.started_for_generation(new_generation, url, &mut new_destination));
        std::fs::write(&new_destination, b"new").unwrap();
        manager.completed_for_generation(old_generation, url, Some(new_destination.clone()), true);
        assert_eq!(manager.items[0].status, DownloadStatus::InProgress);
        manager.completed_for_generation(new_generation, url, Some(new_destination), true);
        assert_eq!(manager.items[0].status, DownloadStatus::Completed);
        manager.reset();
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn pending_downloads_have_a_hard_limit() {
        let directory = test_directory("pending-limit");
        let _ = std::fs::remove_dir_all(&directory);
        let mut manager = DownloadManager::with_directory(directory.clone());
        for index in 0..MAX_PENDING_DOWNLOADS {
            let mut destination = PathBuf::from(format!("file-{index}.txt"));
            let url = format!("https://8.8.8.8/file-{index}.txt");
            assert!(manager.started(&url, &mut destination));
        }
        let mut extra = PathBuf::from("extra.txt");
        assert!(!manager.started("https://8.8.8.8/extra.txt", &mut extra));
        assert_eq!(
            manager
                .items
                .iter()
                .filter(|item| item.status == DownloadStatus::InProgress)
                .count(),
            MAX_PENDING_DOWNLOADS
        );
        manager.reset();
        let _ = std::fs::remove_dir_all(directory);
    }
}
