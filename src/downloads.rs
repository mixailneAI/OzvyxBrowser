use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::html::percent_decode;

const MAX_ITEMS: usize = 100;
const MAX_NAME_BYTES: usize = 180;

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
    status: DownloadStatus,
    created_at: u64,
    finished_at: Option<u64>,
    error: Option<String>,
}

pub struct DownloadManager {
    items: Vec<DownloadItem>,
    next_id: u64,
    directory: PathBuf,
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
        }
    }

    pub fn started(&mut self, url: &str, destination: &mut PathBuf) -> bool {
        if !valid_download_url(url) {
            self.record_failure(url, destination, "invalid_url");
            return false;
        }
        if std::fs::create_dir_all(&self.directory).is_err() {
            self.record_failure(url, destination, "download_failed");
            return false;
        }

        let name = sanitize_file_name(&suggested_file_name(destination, url));
        let path = unique_path(&self.directory, &name);
        *destination = path.clone();
        self.push_item(DownloadItem {
            id: 0,
            url: url.to_string(),
            name,
            path,
            status: DownloadStatus::InProgress,
            created_at: timestamp(),
            finished_at: None,
            error: None,
        });
        true
    }

    pub fn completed(&mut self, url: &str, path: Option<PathBuf>, success: bool) {
        let has_path = path
            .as_ref()
            .map(|path| !path.as_os_str().is_empty())
            .unwrap_or(false);
        let index = self
            .items
            .iter()
            .rposition(|item| {
                item.status == DownloadStatus::InProgress
                    && item.url == url
                    && (!has_path
                        || path
                            .as_ref()
                            .map(|path| item.path.as_path() == path.as_path())
                            .unwrap_or(false))
            })
            .or_else(|| {
                self.items
                    .iter()
                    .rposition(|item| item.status == DownloadStatus::InProgress && item.url == url)
            });
        let Some(index) = index else {
            return;
        };

        let item = &mut self.items[index];
        item.status = if success {
            DownloadStatus::Completed
        } else {
            DownloadStatus::Failed
        };
        item.finished_at = Some(timestamp());
        item.error = if success {
            None
        } else {
            Some("download_failed".to_string())
        };

        if success && let Some(path) = path.filter(|path| !path.as_os_str().is_empty()) {
            item.path = path;
            if let Some(name) = item.path.file_name().and_then(|name| name.to_str()) {
                item.name = sanitize_file_name(name);
            }
        }
    }

    pub fn clear_finished(&mut self) {
        self.items
            .retain(|item| item.status == DownloadStatus::InProgress);
    }

    pub fn path_for_id(&self, id: u64) -> Option<PathBuf> {
        self.items
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.path.clone())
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
                    "path": item.path.to_string_lossy().to_string(),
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
        if self.items.len() > MAX_ITEMS {
            let position = self
                .items
                .iter()
                .position(|item| item.status != DownloadStatus::InProgress)
                .unwrap_or(0);
            self.items.remove(position);
        }
    }

    fn record_failure(&mut self, url: &str, destination: &Path, error: &str) {
        let now = timestamp();
        self.push_item(DownloadItem {
            id: 0,
            url: url.to_string(),
            name: sanitize_file_name(&suggested_file_name(destination, url)),
            path: destination.to_path_buf(),
            status: DownloadStatus::Failed,
            created_at: now,
            finished_at: Some(now),
            error: Some(error.to_string()),
        });
    }
}

fn valid_download_url(value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    if url::Url::parse(value)
        .map(|url| matches!(url.scheme(), "blob" | "data"))
        .unwrap_or(false)
    {
        return true;
    }
    crate::engine::is_external_http(value) || crate::engine::is_local_api(value)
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
    let name = url.path_segments()?.last()?;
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
        .trim_start_matches(|character| character == '.' || character == ' ')
        .trim_end_matches(|character| character == '.' || character == ' ')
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
    const RESERVED: [&str; 11] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    ];
    if RESERVED
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
    {
        name = format!("_{name}");
    }
    name
}

fn unique_path(directory: &Path, name: &str) -> PathBuf {
    let candidate = directory.join(name);
    if !candidate.exists() {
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
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!()
}

pub fn attach_download_handlers<'a>(
    builder: wry::WebViewBuilder<'a>,
    downloads: Arc<Mutex<DownloadManager>>,
) -> wry::WebViewBuilder<'a> {
    let started = Arc::clone(&downloads);
    let completed = Arc::clone(&downloads);
    builder
        .with_download_started_handler(move |url, destination| match started.lock() {
            Ok(mut manager) => manager.started(&url, destination),
            Err(_) => false,
        })
        .with_download_completed_handler(move |url, path, success| {
            if let Ok(mut manager) = completed.lock() {
                manager.completed(&url, path, success);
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
        for value in ["../secret.txt", "..\\secret.txt", "/etc/passwd", "CON"] {
            let name = sanitize_file_name(value);
            assert!(!name.contains('/') && !name.contains('\\'));
            assert!(Path::new(&name).components().count() <= 1);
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
        assert!(!valid_download_url("file:///etc/passwd"));
        assert!(!valid_download_url("ozvyx://article/1"));
    }

    #[test]
    fn manager_tracks_download_completion() {
        let directory = test_directory("manager");
        let _ = std::fs::remove_dir_all(&directory);
        let mut manager = DownloadManager::with_directory(directory.clone());
        let mut destination = PathBuf::from("suggested.txt");
        assert!(manager.started("https://example.com/file.txt", &mut destination));
        assert!(destination.starts_with(&directory));
        manager.completed(
            "https://example.com/file.txt",
            Some(destination.clone()),
            true,
        );
        assert_eq!(manager.items[0].status, DownloadStatus::Completed);
        let _ = std::fs::remove_dir_all(directory);
    }
}
