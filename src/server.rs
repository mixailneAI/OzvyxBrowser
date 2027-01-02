//! Локальный HTTP-сервер: статичные внутренние страницы и JSON API.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::downloads::{self, DownloadManager};
use crate::engine;
use crate::html::percent_decode;
use crate::index::{self, SearchIndex};
use crate::storage::{self, Bookmark, HistoryEntry, QuickSite, Secret, Settings};
use crate::update::{self, UpdateInfo};
use crate::websearch;

pub const API_PORT: u16 = 18765;
pub type SharedSessionToken = Arc<Mutex<String>>;

static API_LOG_LOCK: Mutex<()> = Mutex::new(());
const MAX_API_LOG_BYTES: u64 = 256 * 1024;
const MAX_SERVER_CONNECTIONS: usize = 64;
const SECURITY_HEADERS: &str = "X-Frame-Options: DENY\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: frame-ancestors 'none'\r\nReferrer-Policy: no-referrer\r\n";

struct ConnectionGuard(Arc<AtomicUsize>);

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn new_session_token() -> String {
    crate::random::token()
}

/// Все общие состояния сервера в одном месте.
#[derive(Clone)]
pub struct ServerState {
    pub index: Arc<Mutex<SearchIndex>>,
    pub settings: Arc<Mutex<Settings>>,
    pub bookmarks: Arc<Mutex<Vec<Bookmark>>>,
    pub secrets: Arc<Mutex<Vec<Secret>>>,
    pub quick: Arc<Mutex<Vec<QuickSite>>>,
    pub history: Arc<Mutex<Vec<HistoryEntry>>>,
    pub update_info: Arc<Mutex<Option<UpdateInfo>>>,
    pub downloads: Arc<Mutex<DownloadManager>>,
    pub incognito_downloads: Arc<Mutex<DownloadManager>>,
    pub custom_engine: Arc<AtomicBool>,
    pub settings_path: String,
    pub index_path: String,
    pub bookmarks_path: String,
    pub secrets_path: String,
    pub quick_path: String,
    pub history_path: String,
    pub data_dir: String,
    pub static_dir: String,
    pub normal_session_token: String,
    pub incognito_session_token: SharedSessionToken,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiContext {
    Normal,
    Incognito,
}

pub fn start_server(state: ServerState) -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", API_PORT))?;
    let port = listener.local_addr()?.port();
    let active_connections = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if active_connections.load(Ordering::Relaxed) >= MAX_SERVER_CONNECTIONS {
                continue;
            }
            active_connections.fetch_add(1, Ordering::Relaxed);
            let state = state.clone();
            let guard = ConnectionGuard(Arc::clone(&active_connections));
            std::thread::spawn(move || {
                let _guard = guard;
                handle(stream, state);
            });
        }
    });
    Ok(port)
}

fn handle(mut stream: std::net::TcpStream, state: ServerState) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle_inner(&mut stream, &state)
    }));
    if result.is_err() {
        let body = "{\"error\":\"internal\"}";
        let response = format!(
            "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{SECURITY_HEADERS}\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
    }
}

fn handle_inner(stream: &mut std::net::TcpStream, state: &ServerState) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
    let req = match read_request(stream) {
        Some(request) => request,
        None => {
            let body = "{\"error\":\"bad_request\"}";
            let response = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{SECURITY_HEADERS}\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            return;
        }
    };
    let first_line = req.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let incognito_token = state
        .incognito_session_token
        .lock()
        .map(|token| token.clone())
        .unwrap_or_default();
    let api_context =
        api_request_context(&req, path, &state.normal_session_token, &incognito_token);
    let host_allowed = request_host_allowed(&req);
    let api_allowed = host_allowed && (path.starts_with("/api/health") || api_context.is_some());

    if method == "GET" && !path.starts_with("/api/") && host_allowed {
        let clean = path.split_once('?').map(|(p, _)| p).unwrap_or(path);
        if clean == "/favicon.ico" {
            let response =
                format!("HTTP/1.1 204 No Content\r\nConnection: close\r\n{SECURITY_HEADERS}\r\n");
            let _ = stream.write_all(response.as_bytes());
            return;
        }
        if let Some(asset_name) = clean.strip_prefix("/assets/") {
            let allowed = ["ozvyx-browser.png", "ozvyx-browser.ico"];
            if allowed.contains(&asset_name)
                && let Ok(bytes) =
                    std::fs::read(format!("{}/assets/{}", state.static_dir, asset_name))
            {
                let content_type = if asset_name.ends_with(".png") {
                    "image/png"
                } else {
                    "image/x-icon"
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n{SECURITY_HEADERS}\r\n",
                    content_type,
                    bytes.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&bytes);
                return;
            }
        }
        if let Some(name) = clean.strip_prefix('/') {
            let allowed = [
                "chrome.html",
                "start.html",
                "search.html",
                "settings.html",
                "article.html",
                "bookmarks.html",
                "downloads.html",
            ];
            if allowed.contains(&name)
                && let Ok(bytes) = std::fs::read(format!("{}/{}", state.static_dir, name))
            {
                let header = format!(
                    "HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{SECURITY_HEADERS}\r\n",
                    bytes.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&bytes);
                return;
            }
        }
    }

    let incognito = api_context == Some(ApiContext::Incognito);
    let incognito_forbidden = incognito && incognito_forbidden_path(path);
    let (status, body) = if (!path.starts_with("/api/") && !host_allowed)
        || (path.starts_with("/api/") && !api_allowed)
    {
        (403, "{\"error\":\"forbidden\"}".to_string())
    } else if incognito_forbidden {
        (403, "{\"error\":\"incognito_forbidden\"}".to_string())
    } else if method == "GET" && path.starts_with("/api/health") {
        (
            200,
            serde_json::json!({
                "ok": true,
                "version": update::current_version(),
            })
            .to_string(),
        )
    } else if method == "GET" && is_empty_search_request(path) {
        (200, "[]".to_string())
    } else if method == "GET" && path.starts_with("/api/search") {
        let q = query_param(path, "q");
        if incognito {
            (200, "[]".to_string())
        } else {
            let results = state.index.lock().unwrap().search(&q);
            (200, index::results_to_json(&results))
        }
    } else if method == "GET" && path.starts_with("/api/stats") {
        let count = if incognito {
            0
        } else {
            state.index.lock().unwrap().len()
        };
        (200, format!("{{\"documents\":{}}}", count))
    } else if method == "POST" && path.starts_with("/api/index/crawl") {
        let started = index::start_crawler(Arc::clone(&state.index), state.index_path.clone());
        (200, serde_json::json!({ "started": started }).to_string())
    } else if method == "POST" && path.starts_with("/api/index/clear") {
        let mut idx = state.index.lock().unwrap();
        idx.clear();
        index::save_index(&mut idx, &state.index_path);
        (200, "{\"cleared\":true}".to_string())
    } else if method == "GET" && path.starts_with("/api/article") {
        let id = query_param(path, "id");
        let url = format!("ozvyx://article/{}", id);
        let idx = state.index.lock().unwrap();
        match idx.find_by_url(&url) {
            Some(doc) => (
                200,
                serde_json::json!({
                    "title": doc.title.clone(),
                    "text": doc.text.clone(),
                })
                .to_string(),
            ),
            None => (404, "{\"error\":\"not_found\"}".to_string()),
        }
    } else if method == "GET" && path.starts_with("/api/suggest") {
        let q = query_param(path, "q");
        let local = if incognito {
            Vec::new()
        } else {
            state.index.lock().unwrap().suggest(&q)
        };
        let mut items: Vec<serde_json::Value> = local
            .iter()
            .map(|r| {
                serde_json::json!({
                    "type": "page",
                    "title": r.title.clone(),
                    "url": r.url.clone(),
                })
            })
            .collect();
        let suggestions = if incognito {
            websearch::autocomplete_uncached(&q)
        } else {
            websearch::autocomplete(&q)
        };
        if !q.trim().is_empty() {
            for suggestion in suggestions {
                if items
                    .iter()
                    .any(|item| item["title"].as_str() == Some(suggestion.as_str()))
                {
                    continue;
                }
                items.push(serde_json::json!({
                    "type": "query",
                    "title": suggestion,
                    "url": "",
                }));
                if items.len() >= 8 {
                    break;
                }
            }
        }
        (200, serde_json::Value::Array(items).to_string())
    } else if method == "GET" && path.starts_with("/api/images") {
        let q = query_param(path, "q");
        (200, websearch::images_to_json(&websearch::image_search(&q)))
    } else if method == "GET" && path.starts_with("/api/videos") {
        let q = query_param(path, "q");
        let results = if incognito {
            websearch::video_search_uncached(&q)
        } else {
            websearch::video_search(&q)
        };
        (200, websearch::videos_to_json(&results))
    } else if method == "GET" && path.starts_with("/api/websearch") {
        let q = query_param(path, "q");
        if !incognito && !q.is_empty() {
            let mut history = state.history.lock().unwrap();
            storage::push_history(&mut history, &q);
            storage::save_history(&history, &state.history_path);
        }
        let results = if incognito {
            websearch::web_search_uncached(&q)
        } else {
            websearch::web_search(&q)
        };
        (200, index::results_to_json(&results))
    } else if method == "POST" && path.starts_with("/api/history/clear") {
        let mut history = state.history.lock().unwrap();
        history.clear();
        storage::save_history(&history, &state.history_path);
        (200, "{\"ok\":true}".to_string())
    } else if method == "GET" && path.starts_with("/api/history") {
        (
            200,
            storage::history_to_json(&state.history.lock().unwrap()),
        )
    } else if method == "GET" && path == "/api/downloads" {
        let manager = if incognito {
            &state.incognito_downloads
        } else {
            &state.downloads
        };
        (200, manager.lock().unwrap().to_json())
    } else if method == "POST" && path == "/api/downloads/clear" {
        let manager = if incognito {
            &state.incognito_downloads
        } else {
            &state.downloads
        };
        let mut manager = manager.lock().unwrap();
        manager.clear_finished();
        (200, manager.to_json())
    } else if method == "POST" && path == "/api/downloads/open" {
        let data = request_json_body(&req);
        let id = data["id"].as_u64().unwrap_or(0);
        let manager = if incognito {
            &state.incognito_downloads
        } else {
            &state.downloads
        };
        let path = manager.lock().unwrap().path_for_id(id);
        match path {
            Some(path) => match downloads::open_folder(&path) {
                Ok(()) => (200, "{\"ok\":true}".to_string()),
                Err(error) => (500, serde_json::json!({ "error": error }).to_string()),
            },
            None => (404, "{\"error\":\"not_found\"}".to_string()),
        }
    } else if method == "POST" && path == "/api/update/install" {
        let data = request_json_body(&req);
        let version = data["version"].as_str().unwrap_or("").to_string();
        let info = state.update_info.lock().unwrap().clone();
        match update::install(&info, &version) {
            Ok(version) => (
                200,
                serde_json::json!({ "ok": true, "version": version }).to_string(),
            ),
            Err(error) => {
                let status = match error.as_str() {
                    "update_not_available" => 409,
                    "unsupported_platform" | "invalid_version" => 400,
                    "checksum_not_published" | "installer_not_published" => 404,
                    "launch_failed" => 500,
                    _ => 502,
                };
                (status, serde_json::json!({ "error": error }).to_string())
            }
        }
    } else if method == "POST" && path.starts_with("/api/update/dismiss") {
        let data = request_json_body(&req);
        let version = data["version"].as_str().unwrap_or("").to_string();
        {
            let mut s = state.settings.lock().unwrap();
            s.dismissed_update = version;
            s.save(&state.settings_path);
        }
        (200, "{\"ok\":true}".to_string())
    } else if method == "GET" && path.starts_with("/api/update") {
        let current = update::current_version().to_string();
        let info = state.update_info.lock().unwrap().clone();
        let dismissed = state.settings.lock().unwrap().dismissed_update.clone();
        let available = info
            .as_ref()
            .map(|i| update::is_newer_version(&i.version, &current) && i.version != dismissed)
            .unwrap_or(false);
        let (version, url, notes) = match info {
            Some(i) => (i.version, i.url, i.notes),
            None => (String::new(), String::new(), String::new()),
        };
        (
            200,
            serde_json::json!({
                "current": current,
                "available": available,
                "install_supported": update::install_supported(),
                "version": version,
                "url": url,
                "notes": notes,
            })
            .to_string(),
        )
    } else if method == "POST" && path.starts_with("/api/quick/add") {
        let data = request_json_body(&req);
        let name = data["name"].as_str().unwrap_or("").to_string();
        let mut url = data["url"].as_str().unwrap_or("").to_string();
        if url.is_empty() || url.len() > 2_048 || name.len() > 256 {
            (400, "{\"error\":\"invalid_param\"}".to_string())
        } else {
            if !url.starts_with("http://") && !url.starts_with("https://") {
                url = format!("https://{}", url);
            }
            if !engine::is_external_http(&url) {
                (400, "{\"error\":\"invalid_url\"}".to_string())
            } else {
                let name = if name.is_empty() { url.clone() } else { name };
                let mut q = state.quick.lock().unwrap();
                if let Some(existing) = q.iter_mut().find(|s| s.url == url) {
                    existing.name = name;
                } else {
                    q.push(QuickSite { name, url });
                }
                storage::save_quick(&q, &state.quick_path);
                (200, storage::quick_to_json(&q))
            }
        }
    } else if method == "POST" && path.starts_with("/api/quick/remove") {
        let data = request_json_body(&req);
        let url = data["url"].as_str().unwrap_or("").to_string();
        let mut q = state.quick.lock().unwrap();
        q.retain(|s| s.url != url);
        storage::save_quick(&q, &state.quick_path);
        (200, storage::quick_to_json(&q))
    } else if method == "GET" && path.starts_with("/api/quick") {
        (200, storage::quick_to_json(&state.quick.lock().unwrap()))
    } else if method == "POST" && path.starts_with("/api/secrets/add") {
        let body = request_json_body(&req);
        let name = body["name"].as_str().unwrap_or("").to_string();
        let value = body["value"].as_str().unwrap_or("").to_string();
        if name.is_empty() || value.is_empty() {
            (400, "{\"error\":\"empty_param\"}".to_string())
        } else {
            let mut secs = state.secrets.lock().unwrap();
            if let Some(existing) = secs.iter_mut().find(|s| s.name == name) {
                existing.value = value;
            } else {
                secs.push(Secret { name, value });
            }
            storage::save_secrets(&secs, &state.secrets_path);
            (200, storage::secrets_public_json(&secs))
        }
    } else if method == "POST" && path.starts_with("/api/secrets/remove") {
        let body = request_json_body(&req);
        let name = body["name"].as_str().unwrap_or("");
        let mut secs = state.secrets.lock().unwrap();
        secs.retain(|s| s.name != name);
        storage::save_secrets(&secs, &state.secrets_path);
        (200, storage::secrets_public_json(&secs))
    } else if method == "POST" && path.starts_with("/api/secrets/reveal") {
        let body = request_json_body(&req);
        let name = body["name"].as_str().unwrap_or("");
        let secs = state.secrets.lock().unwrap();
        match secs.iter().find(|s| s.name == name) {
            Some(secret) => (
                200,
                serde_json::json!({
                    "name": secret.name,
                    "value": secret.value,
                })
                .to_string(),
            ),
            None => (404, "{\"error\":\"not_found\"}".to_string()),
        }
    } else if method == "GET" && path.starts_with("/api/secrets") {
        (
            200,
            storage::secrets_public_json(&state.secrets.lock().unwrap()),
        )
    } else if method == "POST" && path.starts_with("/api/bookmarks/add") {
        let data = request_json_body(&req);
        let url = data["url"].as_str().unwrap_or("").to_string();
        let title = data["title"].as_str().unwrap_or("").to_string();
        if url.is_empty() || url.len() > 2_048 || title.len() > 4_096 {
            (400, "{\"error\":\"invalid_param\"}".to_string())
        } else if !engine::is_external_http(&url) {
            (400, "{\"error\":\"invalid_url\"}".to_string())
        } else {
            let mut bms = state.bookmarks.lock().unwrap();
            if let Some(existing) = bms.iter_mut().find(|b| b.url == url) {
                existing.title = title;
            } else {
                bms.push(Bookmark { url, title });
            }
            storage::save_bookmarks(&bms, &state.bookmarks_path);
            (200, storage::bookmarks_to_json(&bms))
        }
    } else if method == "POST" && path.starts_with("/api/bookmarks/remove") {
        let data = request_json_body(&req);
        let url = data["url"].as_str().unwrap_or("").to_string();
        let mut bms = state.bookmarks.lock().unwrap();
        bms.retain(|b| b.url != url);
        storage::save_bookmarks(&bms, &state.bookmarks_path);
        (200, storage::bookmarks_to_json(&bms))
    } else if method == "GET" && path.starts_with("/api/bookmarks") {
        (
            200,
            storage::bookmarks_to_json(&state.bookmarks.lock().unwrap()),
        )
    } else if method == "POST" && path.starts_with("/api/settings/set") {
        let data = request_json_body(&req);
        {
            let mut s = state.settings.lock().unwrap();
            let native_enabled = cfg!(feature = "native-renderer");
            s.engine = if native_enabled {
                "native".to_string()
            } else {
                "webview".to_string()
            };
            state.custom_engine.store(native_enabled, Ordering::Relaxed);
            if let Some(v) = json_param_opt(&data, "theme")
                && (v == "light" || v == "dark")
            {
                s.theme = v;
            }
            if let Some(v) = json_param_opt(&data, "search_engine")
                && (v == "ozvyx" || v == "google")
            {
                s.search_engine = v;
            }
            if let Some(v) = json_param_opt(&data, "show_toolbar") {
                s.show_toolbar = v == "true" || v == "1";
            }
            if let Some(v) = json_param_opt(&data, "toolbar_position")
                && (v == "top" || v == "bottom" || v == "left" || v == "right")
            {
                s.toolbar_position = v;
            }
            if let Some(v) = json_param_opt(&data, "animations") {
                s.animations = v == "true" || v == "1";
            }
            if let Some(v) = json_param_opt(&data, "check_updates") {
                s.check_updates = v == "true" || v == "1";
            }
            if let Some(v) = json_param_opt(&data, "incognito") {
                let value = v == "true" || v == "1";
                s.incognito = value;
            }
            if let Some(v) = json_param_opt(&data, "accent")
                && storage::is_hex_color(&v)
            {
                s.accent = v;
            }
            s.save(&state.settings_path);
        }
        (
            200,
            storage::settings_to_json(&state.settings.lock().unwrap()),
        )
    } else if method == "GET" && path.starts_with("/api/settings") {
        (
            200,
            storage::settings_to_json(&state.settings.lock().unwrap()),
        )
    } else {
        (404, "{\"error\":\"unknown_route\"}".to_string())
    };

    let log_path: String = path
        .split('?')
        .next()
        .unwrap_or(path)
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .take(512)
        .collect();
    let log_line = format!(
        "{} {} {} -> {}\n",
        chrono_free_timestamp(),
        method,
        log_path,
        status
    );
    if api_context == Some(ApiContext::Normal) {
        append_api_log(&state.data_dir, &log_line);
    }

    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Error",
    };
    let response = format!(
        "HTTP/1.1 {} {}\r\nCache-Control: no-store\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{SECURITY_HEADERS}\r\n{}",
        status,
        reason,
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
}

const MAX_REQUEST_HEADER_BYTES: usize = 65_536;
const MAX_REQUEST_BODY_BYTES: usize = 1_048_576;

fn read_request<R: Read>(reader: &mut R) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        let count = reader.read(&mut chunk).ok()?;
        if count == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            let end = end + 4;
            if end > MAX_REQUEST_HEADER_BYTES {
                return None;
            }
            break end;
        }
        if bytes.len() > MAX_REQUEST_HEADER_BYTES {
            return None;
        }
    };

    let headers = String::from_utf8_lossy(&bytes[..header_end]);
    let content_length = match header_value(&headers, "content-length") {
        Some(value) => value.parse::<usize>().ok()?,
        None => 0,
    };
    if content_length > MAX_REQUEST_BODY_BYTES {
        return None;
    }
    let request_len = header_end.checked_add(content_length)?;
    while bytes.len() < request_len {
        let count = reader.read(&mut chunk).ok()?;
        if count == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    bytes.truncate(request_len);
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn request_json_body(request: &str) -> serde_json::Value {
    request
        .split_once("\r\n\r\n")
        .and_then(|(_, body)| serde_json::from_str(body).ok())
        .unwrap_or(serde_json::Value::Null)
}

fn json_param_opt(body: &serde_json::Value, name: &str) -> Option<String> {
    match body.get(name) {
        Some(serde_json::Value::String(value)) => Some(value.clone()),
        Some(serde_json::Value::Bool(value)) => Some(value.to_string()),
        Some(serde_json::Value::Number(value)) => Some(value.to_string()),
        _ => None,
    }
}

fn header_value<'a>(request: &'a str, name: &str) -> Option<&'a str> {
    let headers = request
        .split_once("\r\n\r\n")
        .map(|(headers, _)| headers)
        .unwrap_or(request);
    headers.lines().skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.eq_ignore_ascii_case(name) {
            Some(value.trim())
        } else {
            None
        }
    })
}

fn request_host_allowed(request: &str) -> bool {
    header_value(request, "host")
        .map(|host| {
            host.eq_ignore_ascii_case("127.0.0.1:18765")
                || host.eq_ignore_ascii_case("localhost:18765")
        })
        .unwrap_or(false)
}

fn api_request_context(
    request: &str,
    path: &str,
    normal_token: &str,
    incognito_token: &str,
) -> Option<ApiContext> {
    if path.starts_with("/api/health")
        || normal_token.is_empty()
        || incognito_token.is_empty()
        || !request_host_allowed(request)
    {
        return None;
    }
    let context = session_cookie_context(request, normal_token, incognito_token)?;
    if header_value(request, "sec-fetch-site")
        .map(|value| value.eq_ignore_ascii_case("same-origin"))
        .unwrap_or(false)
    {
        return Some(context);
    }
    if header_value(request, "origin")
        .map(|origin| origin == "http://127.0.0.1:18765" || origin == "http://localhost:18765")
        .unwrap_or(false)
    {
        Some(context)
    } else {
        None
    }
}

fn token_equals(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (left, right) in left.bytes().zip(right.bytes()) {
        difference |= left ^ right;
    }
    difference == 0
}

fn session_cookie_context(
    request: &str,
    normal_token: &str,
    incognito_token: &str,
) -> Option<ApiContext> {
    let cookies = header_value(request, "cookie")?;
    cookies.split(';').find_map(|cookie| {
        let (name, value) = cookie.trim().split_once('=')?;
        if name != "ozvyx_session" {
            return None;
        }
        if token_equals(value, normal_token) {
            Some(ApiContext::Normal)
        } else if token_equals(value, incognito_token) {
            Some(ApiContext::Incognito)
        } else {
            None
        }
    })
}

fn append_api_log(data_dir: &str, line: &str) {
    let Ok(_guard) = API_LOG_LOCK.lock() else {
        return;
    };
    let path = std::path::Path::new(data_dir).join("api.log");
    let should_rotate = path
        .metadata()
        .map(|metadata| metadata.len() >= MAX_API_LOG_BYTES)
        .unwrap_or(false);
    if should_rotate {
        let rotated = path.with_extension("log.1");
        let _ = std::fs::remove_file(&rotated);
        let _ = std::fs::rename(&path, rotated);
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(&path) {
        #[cfg(windows)]
        let _ = storage::protect_windows_file(&path);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        let _ = file.write_all(line.as_bytes());
    }
}

fn chrono_free_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("t={}", secs)
}

fn incognito_forbidden_path(path: &str) -> bool {
    path.starts_with("/api/index/")
        || path.starts_with("/api/article")
        || path.starts_with("/api/history")
        || path.starts_with("/api/bookmarks")
        || path.starts_with("/api/secrets")
        || path.starts_with("/api/quick")
        || path.starts_with("/api/settings/set")
        || path.starts_with("/api/update/")
}

fn is_empty_search_request(path: &str) -> bool {
    [
        "/api/search",
        "/api/suggest",
        "/api/images",
        "/api/videos",
        "/api/websearch",
    ]
    .iter()
    .any(|prefix| path.starts_with(prefix))
        && query_param(path, "q").trim().is_empty()
}

fn query_param(path: &str, name: &str) -> String {
    query_param_opt(path, name).unwrap_or_default()
}

fn query_param_opt(path: &str, name: &str) -> Option<String> {
    let query = path.split_once('?')?.1;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == name
        {
            return Some(percent_decode(&v.replace('+', " ")));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        ApiContext, MAX_API_LOG_BYTES, api_request_context, append_api_log, header_value,
        incognito_forbidden_path, new_session_token, read_request, request_json_body,
    };
    use std::io::{Cursor, Read};

    struct OneByteReader {
        inner: Cursor<Vec<u8>>,
    }

    impl Read for OneByteReader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let length = buffer.len().min(1);
            self.inner.read(&mut buffer[..length])
        }
    }

    #[test]
    fn incognito_blocks_personal_data_routes() {
        for path in [
            "/api/index/crawl",
            "/api/article?id=1",
            "/api/history",
            "/api/bookmarks",
            "/api/secrets/reveal",
            "/api/quick",
            "/api/settings/set",
            "/api/update/install",
        ] {
            assert!(
                incognito_forbidden_path(path),
                "route should be blocked: {path}"
            );
        }
        for path in [
            "/api/settings",
            "/api/downloads",
            "/api/search",
            "/api/suggest",
            "/api/websearch",
        ] {
            assert!(
                !incognito_forbidden_path(path),
                "route should remain available: {path}"
            );
        }
    }

    #[test]
    fn reads_fragmented_json_body() {
        let body = br#"{"name":"test","value":"secret"}"#;
        let mut request = format!(
            "POST /api/secrets/add HTTP/1.1\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        request.extend_from_slice(body);
        let mut reader = OneByteReader {
            inner: Cursor::new(request),
        };
        let parsed = read_request(&mut reader).expect("request should be readable");
        assert_eq!(request_json_body(&parsed)["name"].as_str(), Some("test"));
        assert_eq!(request_json_body(&parsed)["value"].as_str(), Some("secret"));
    }

    #[test]
    fn rejects_oversized_declared_body() {
        let request = b"POST /api/secrets/add HTTP/1.1\r\nContent-Length: 1048577\r\n\r\n";
        let mut reader = Cursor::new(request.to_vec());
        assert!(read_request(&mut reader).is_none());
    }

    #[test]
    fn api_requires_loopback_host_and_valid_session() {
        let normal = "0123456789abcdef0123456789abcdef";
        let incognito = "fedcba9876543210fedcba9876543210";
        let request_with = |token: &str| {
            format!(
                "GET /api/settings HTTP/1.1\r\nHost: 127.0.0.1:18765\r\nSec-Fetch-Site: same-origin\r\nCookie: theme=dark; ozvyx_session={}\r\n\r\n",
                token
            )
        };
        let local = request_with(normal);
        let private = request_with(incognito);
        let missing_cookie = "GET /api/settings HTTP/1.1\r\nHost: 127.0.0.1:18765\r\nSec-Fetch-Site: same-origin\r\n\r\n";
        let wrong_cookie = "GET /api/settings HTTP/1.1\r\nHost: 127.0.0.1:18765\r\nSec-Fetch-Site: same-origin\r\nCookie: ozvyx_session=wrong\r\n\r\n";
        let rebound = "GET /api/settings HTTP/1.1\r\nHost: evil.example:18765\r\nSec-Fetch-Site: same-origin\r\nCookie: ozvyx_session=0123456789abcdef0123456789abcdef\r\n\r\n";
        let cross_site = "GET /api/settings HTTP/1.1\r\nHost: 127.0.0.1:18765\r\nSec-Fetch-Site: cross-site\r\nOrigin: https://evil.example\r\nCookie: ozvyx_session=0123456789abcdef0123456789abcdef\r\n\r\n";
        assert_eq!(
            api_request_context(&local, "/api/settings", normal, incognito),
            Some(ApiContext::Normal)
        );
        assert_eq!(
            api_request_context(&private, "/api/settings", normal, incognito),
            Some(ApiContext::Incognito)
        );
        assert_eq!(
            api_request_context(missing_cookie, "/api/settings", normal, incognito),
            None
        );
        assert_eq!(
            api_request_context(wrong_cookie, "/api/settings", normal, incognito),
            None
        );
        assert_eq!(
            api_request_context(rebound, "/api/settings", normal, incognito),
            None
        );
        assert_eq!(
            api_request_context(cross_site, "/api/settings", normal, incognito),
            None
        );
        assert_eq!(
            api_request_context(
                "GET /api/health HTTP/1.1\r\n\r\n",
                "/api/health",
                normal,
                incognito
            ),
            None
        );
    }

    #[test]
    fn headers_cannot_be_injected_through_body() {
        let request = "POST /api/settings HTTP/1.1\r\nHost: 127.0.0.1:18765\r\nSec-Fetch-Site: same-origin\r\n\r\nCookie: ozvyx_session=0123456789abcdef0123456789abcdef";
        assert_eq!(header_value(request, "cookie"), None);
        assert!(
            api_request_context(
                request,
                "/api/settings",
                "0123456789abcdef0123456789abcdef",
                "fedcba9876543210fedcba9876543210"
            )
            .is_none()
        );
    }

    #[test]
    fn session_tokens_are_long_hex_values() {
        let first = new_session_token();
        let second = new_session_token();
        assert_eq!(first.len(), 64);
        assert!(first.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn api_log_rotates_at_the_size_budget() {
        let directory =
            std::env::temp_dir().join(format!("ozvyx-api-log-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&directory);
        let log = directory.join("api.log");
        std::fs::write(&log, vec![b'x'; MAX_API_LOG_BYTES as usize]).unwrap();
        append_api_log(&directory.to_string_lossy(), "new entry\n");
        assert!(directory.join("api.log.1").is_file());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "new entry\n");
        let _ = std::fs::remove_dir_all(&directory);
    }
}
