//! Хранилища настроек, секретов и закладок (JSON рядом с exe).

use std::io::{Read, Write};
use std::path::Path;

const MAX_HISTORY_FILE_BYTES: usize = 1_000_000;
const MAX_HISTORY_QUERY_BYTES: usize = 2_048;

pub(crate) fn read_bounded(path: &str, limit: u64) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > limit {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn truncate_utf8(value: &mut String, limit: usize) {
    if value.len() <= limit {
        return;
    }
    let mut end = limit;
    while end > 0 && !value.is_char_boundary(end) {
        end -= 1;
    }
    value.truncate(end);
}

#[cfg(windows)]
fn acl_error(stage: &str) -> std::io::Error {
    std::io::Error::other(format!("{stage}: {}", std::io::Error::last_os_error()))
}

#[cfg(windows)]
pub(crate) fn protect_windows_file(path: &Path) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION,
        SetFileSecurityW, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(acl_error("OpenProcessToken"));
        }
        let result = (|| {
            let mut required = 0u32;
            GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut required);
            if required == 0 {
                return Err(acl_error("GetTokenInformation size"));
            }
            let mut buffer = vec![0u64; (required as usize).div_ceil(8)];
            let buffer_len = (buffer.len() * 8) as u32;
            if GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr() as *mut c_void,
                buffer_len,
                &mut required,
            ) == 0
            {
                return Err(acl_error("GetTokenInformation data"));
            }
            let token_user = &*(buffer.as_ptr() as *const TOKEN_USER);
            let mut sid_string = std::ptr::null_mut();
            if ConvertSidToStringSidW(token_user.User.Sid, &mut sid_string) == 0 {
                return Err(acl_error("ConvertSidToStringSidW"));
            }
            let sid = {
                let mut len = 0usize;
                while *sid_string.add(len) != 0 {
                    len += 1;
                }
                String::from_utf16_lossy(std::slice::from_raw_parts(sid_string, len))
            };
            LocalFree(sid_string as _);
            let sddl = format!("D:PAI(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
            let sddl_wide: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
            let mut security_descriptor = std::ptr::null_mut();
            let mut descriptor_size = 0u32;
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_wide.as_ptr(),
                SDDL_REVISION_1,
                &mut security_descriptor,
                &mut descriptor_size,
            ) == 0
            {
                return Err(acl_error(
                    "ConvertStringSecurityDescriptorToSecurityDescriptorW",
                ));
            }
            let result = SetFileSecurityW(
                path_wide.as_ptr(),
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                security_descriptor,
            );
            LocalFree(security_descriptor);
            if result == 0 {
                Err(acl_error("SetFileSecurityW"))
            } else {
                Ok(())
            }
        })();
        CloseHandle(token);
        result
    }
}

pub(crate) fn write_atomic(path: &str, contents: &str, private: bool) -> std::io::Result<()> {
    #[cfg(not(any(unix, windows)))]
    let _ = private;
    let path = Path::new(path);
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    #[cfg(unix)]
    let parent_existed = parent.exists();
    std::fs::create_dir_all(parent)?;
    #[cfg(unix)]
    if private && !parent_existed {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    }
    let temporary = parent.join(format!(".ozvyx-{}.tmp", crate::random::token()));
    let result = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        #[cfg(windows)]
        if private {
            protect_windows_file(&temporary)?;
        }
        file.write_all(contents.as_bytes())?;
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

#[derive(Clone)]
pub struct Settings {
    pub engine: String,
    pub theme: String,
    pub search_engine: String,
    pub show_toolbar: bool,
    pub toolbar_position: String,
    pub animations: bool,
    pub check_updates: bool,
    pub dismissed_update: String,
    pub incognito: bool,
    pub accent: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            engine: "webview".to_string(),
            theme: "dark".to_string(),
            search_engine: "ozvyx".to_string(),
            show_toolbar: true,
            toolbar_position: "bottom".to_string(),
            animations: true,
            check_updates: true,
            dismissed_update: String::new(),
            incognito: false,
            accent: "#8b5cf6".to_string(),
        }
    }
}

impl Settings {
    pub fn load(path: &str) -> Self {
        let mut s = Settings::default();
        if let Some(content) = read_bounded(path, 1_000_000)
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&content)
        {
            if let Some(t) = v["theme"].as_str()
                && (t == "light" || t == "dark")
            {
                s.theme = t.to_string();
            }
            if let Some(e) = v["search_engine"].as_str()
                && (e == "ozvyx" || e == "google")
            {
                s.search_engine = e.to_string();
            }
            if let Some(b) = v["show_toolbar"].as_bool() {
                s.show_toolbar = b;
            }
            if let Some(p) = v["toolbar_position"].as_str()
                && (p == "top" || p == "bottom" || p == "left" || p == "right")
            {
                s.toolbar_position = p.to_string();
            }
            if let Some(b) = v["animations"].as_bool() {
                s.animations = b;
            }
            if let Some(b) = v["check_updates"].as_bool() {
                s.check_updates = b;
            }
            if let Some(d) = v["dismissed_update"].as_str() {
                s.dismissed_update = d.to_string();
            }
            if let Some(b) = v["incognito"].as_bool() {
                s.incognito = b;
            }
            if let Some(a) = v["accent"].as_str()
                && is_hex_color(a)
            {
                s.accent = a.to_string();
            }
        }
        s
    }

    pub fn save(&self, path: &str) {
        if let Err(error) = write_atomic(path, &settings_to_json(self), true) {
            eprintln!("Failed to save settings: {}", error);
        }
    }
}

pub fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

pub fn settings_to_json(s: &Settings) -> String {
    serde_json::json!({
        "engine": s.engine,
        "theme": s.theme,
        "search_engine": s.search_engine,
        "show_toolbar": s.show_toolbar,
        "toolbar_position": s.toolbar_position,
        "animations": s.animations,
        "check_updates": s.check_updates,
        "dismissed_update": s.dismissed_update,
        "incognito": s.incognito,
        "accent": s.accent,
    })
    .to_string()
}

pub struct Secret {
    pub name: String,
    pub value: String,
}

pub fn load_secrets(path: &str) -> Vec<Secret> {
    let mut secrets = Vec::new();
    if let Some(content) = read_bounded(path, 1_000_000)
        && let Ok(serde_json::Value::Array(arr)) =
            serde_json::from_str::<serde_json::Value>(&content)
    {
        for v in arr {
            if let (Some(name), Some(value)) = (v["name"].as_str(), v["value"].as_str()) {
                secrets.push(Secret {
                    name: name.to_string(),
                    value: value.to_string(),
                });
            }
        }
    }
    secrets
}

pub fn save_secrets(secrets: &[Secret], path: &str) {
    if let Err(error) = write_atomic(path, &secrets_to_json(secrets), true) {
        eprintln!("Failed to save secrets: {}", error);
    }
}

pub fn secrets_to_json(secrets: &[Secret]) -> String {
    let arr: Vec<serde_json::Value> = secrets
        .iter()
        .map(|s| {
            serde_json::json!({
                "name": s.name.clone(),
                "value": s.value.clone(),
            })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

pub fn secrets_public_json(secrets: &[Secret]) -> String {
    let arr: Vec<serde_json::Value> = secrets
        .iter()
        .map(|s| serde_json::json!({ "name": s.name.clone() }))
        .collect();
    serde_json::Value::Array(arr).to_string()
}

pub struct Bookmark {
    pub url: String,
    pub title: String,
}

pub fn load_bookmarks(path: &str) -> Vec<Bookmark> {
    let mut bookmarks = Vec::new();
    if let Some(content) = read_bounded(path, 1_000_000)
        && let Ok(serde_json::Value::Array(arr)) =
            serde_json::from_str::<serde_json::Value>(&content)
    {
        for v in arr {
            if let (Some(url), Some(title)) = (v["url"].as_str(), v["title"].as_str()) {
                bookmarks.push(Bookmark {
                    url: url.to_string(),
                    title: title.to_string(),
                });
            }
        }
    }
    bookmarks
}

pub fn save_bookmarks(bookmarks: &[Bookmark], path: &str) {
    if let Err(error) = write_atomic(path, &bookmarks_to_json(bookmarks), true) {
        eprintln!("Failed to save bookmarks: {}", error);
    }
}

pub fn bookmarks_to_json(bookmarks: &[Bookmark]) -> String {
    let arr: Vec<serde_json::Value> = bookmarks
        .iter()
        .map(|b| {
            serde_json::json!({
                "url": b.url.clone(),
                "title": b.title.clone(),
            })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

pub struct QuickSite {
    pub name: String,
    pub url: String,
}

pub fn default_quick_sites() -> Vec<QuickSite> {
    vec![
        QuickSite {
            name: "Википедия".to_string(),
            url: "https://ru.wikipedia.org".to_string(),
        },
        QuickSite {
            name: "GitHub".to_string(),
            url: "https://github.com".to_string(),
        },
        QuickSite {
            name: "YouTube".to_string(),
            url: "https://www.youtube.com".to_string(),
        },
        QuickSite {
            name: "Rutube".to_string(),
            url: "https://rutube.ru".to_string(),
        },
    ]
}

pub fn load_quick(path: &str) -> Vec<QuickSite> {
    let Some(content) = read_bounded(path, 1_000_000) else {
        return default_quick_sites();
    };
    let mut sites = Vec::new();
    if let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(&content) {
        for v in arr {
            if let (Some(name), Some(url)) = (v["name"].as_str(), v["url"].as_str()) {
                sites.push(QuickSite {
                    name: name.to_string(),
                    url: url.to_string(),
                });
            }
        }
    }
    sites
}

pub fn save_quick(sites: &[QuickSite], path: &str) {
    if let Err(error) = write_atomic(path, &quick_to_json(sites), true) {
        eprintln!("Failed to save quick sites: {}", error);
    }
}

pub fn quick_to_json(sites: &[QuickSite]) -> String {
    let arr: Vec<serde_json::Value> = sites
        .iter()
        .map(|s| {
            serde_json::json!({
                "name": s.name.clone(),
                "url": s.url.clone(),
            })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

pub struct HistoryEntry {
    pub query: String,
    pub ts: u64,
}

pub fn load_history(path: &str) -> Vec<HistoryEntry> {
    let mut entries = Vec::new();
    if let Some(content) = read_bounded(path, MAX_HISTORY_FILE_BYTES as u64)
        && let Ok(serde_json::Value::Array(arr)) =
            serde_json::from_str::<serde_json::Value>(&content)
    {
        for v in arr {
            if let Some(query) = v["query"].as_str() {
                entries.push(HistoryEntry {
                    query: query.to_string(),
                    ts: v["ts"].as_u64().unwrap_or(0),
                });
            }
        }
    }
    entries.truncate(100);
    for entry in &mut entries {
        truncate_utf8(&mut entry.query, MAX_HISTORY_QUERY_BYTES);
    }
    while !entries.is_empty() && history_to_json(&entries).len() > MAX_HISTORY_FILE_BYTES {
        entries.pop();
    }
    entries
}

pub fn save_history(entries: &[HistoryEntry], path: &str) {
    let json = history_to_json_bounded(entries);
    if let Err(error) = write_atomic(path, &json, true) {
        eprintln!("Failed to save history: {}", error);
    }
}

pub fn history_to_json(entries: &[HistoryEntry]) -> String {
    let arr: Vec<serde_json::Value> = entries
        .iter()
        .map(|e| {
            serde_json::json!({
                "query": e.query.clone(),
                "ts": e.ts,
            })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

fn history_to_json_bounded(entries: &[HistoryEntry]) -> String {
    let mut end = entries.len();
    loop {
        let json = history_to_json(&entries[..end]);
        if json.len() <= MAX_HISTORY_FILE_BYTES || end == 0 {
            return json;
        }
        end -= 1;
    }
}

/// Добавляет запрос в начало истории (без дубликатов), лимит 100 записей.
pub fn push_history(entries: &mut Vec<HistoryEntry>, query: &str) {
    let mut query = query.trim().to_string();
    truncate_utf8(&mut query, MAX_HISTORY_QUERY_BYTES);
    if query.is_empty() {
        return;
    }
    entries.retain(|e| e.query != query);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    entries.insert(0, HistoryEntry { query, ts });
    entries.truncate(100);
    while !entries.is_empty() && history_to_json(entries).len() > MAX_HISTORY_FILE_BYTES {
        entries.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HistoryEntry, MAX_HISTORY_FILE_BYTES, MAX_HISTORY_QUERY_BYTES, load_history, push_history,
        save_history, write_atomic,
    };

    #[test]
    fn atomic_write_replaces_file_and_protects_private_data() {
        let path =
            std::env::temp_dir().join(format!("ozvyx-atomic-write-{}.json", std::process::id()));
        let path_string = path.to_string_lossy().to_string();
        std::fs::write(&path, "old").unwrap();
        write_atomic(&path_string, "first", true).unwrap();
        write_atomic(&path_string, "second", true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn history_save_load_respects_serialized_budget() {
        let path =
            std::env::temp_dir().join(format!("ozvyx-history-budget-{}.json", std::process::id()));
        let path_string = path.to_string_lossy().to_string();
        let entries: Vec<HistoryEntry> = (0..100)
            .map(|ts| HistoryEntry {
                query: "x".repeat(10_000),
                ts,
            })
            .collect();
        save_history(&entries, &path_string);
        assert!(std::fs::metadata(&path).unwrap().len() <= MAX_HISTORY_FILE_BYTES as u64);
        let loaded = load_history(&path_string);
        assert!(!loaded.is_empty());
        assert!(loaded.len() < entries.len());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn history_queries_are_bounded_on_utf8_boundaries() {
        let mut entries = Vec::new();
        push_history(&mut entries, &"İ".repeat(5_000));
        assert_eq!(entries.len(), 1);
        assert!(entries[0].query.len() <= MAX_HISTORY_QUERY_BYTES);
        assert!(entries[0].query.is_char_boundary(entries[0].query.len()));
    }
}
