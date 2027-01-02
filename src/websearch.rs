//! Внешний поиск: веб-результаты, картинки, видео и автодополнение.
//!
//! Видео ищутся как у обычных поисковиков: берём сайты из веб-выдачи
//! по запросу, открываем их и извлекаем плееры и видео-файлы со любых
//! платформ (YouTube, Vimeo, Rutube, VK, OK и прямые .mp4/.webm).
//! Если на страницах ничего не найдено — fallback на видео-выдачу DuckDuckGo.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use crate::html::{
    attribute_value, decode_entities, extract_title, html_to_text, meta_content, percent_decode,
    percent_encode,
};
use crate::index::SearchResult;

type Cache<T> = OnceLock<Mutex<HashMap<String, (Instant, Vec<T>)>>>;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .resolver(crate::engine::resolve_socket_addrs)
        .timeout_connect(std::time::Duration::from_secs(4))
        .timeout(std::time::Duration::from_secs(10))
        .build()
}

fn is_public_url(value: &str) -> bool {
    !value.is_empty() && crate::engine::resolve_fetch_url(value).is_ok()
}

fn get_body(agent: &ureq::Agent, url: &str, referer: Option<&str>) -> Option<String> {
    let url = match crate::engine::resolve_fetch_url(url) {
        Ok(url) => url,
        Err(_) => return None,
    };
    let mut req = agent.get(&url).set("User-Agent", UA);
    if let Some(r) = referer {
        req = req.set("Referer", r);
    }
    let response = req.call().ok()?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(3_000_001)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 3_000_000 {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn extract_vqd(html: &str) -> Option<String> {
    let pos = html.find("vqd")?;
    let bytes = html.as_bytes();
    let mut start = pos + 3;
    while start < bytes.len()
        && (bytes[start] == b'=' || bytes[start] == b'"' || bytes[start] == b'\'')
    {
        start += 1;
    }
    let mut end = start;
    while end < bytes.len() {
        let c = bytes[end] as char;
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            end += 1;
        } else {
            break;
        }
    }
    if end > start {
        Some(html[start..end].to_string())
    } else {
        None
    }
}

pub fn web_search(query: &str) -> Vec<SearchResult> {
    static CACHE: Cache<SearchResult> = OnceLock::new();
    let key = query.to_lowercase();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some((ts, results)) = map.get(&key)
        && ts.elapsed() < std::time::Duration::from_secs(120)
    {
        return results.clone();
    }
    let results = web_search_uncached(query);
    if !results.is_empty()
        && let Ok(mut map) = cache.lock()
    {
        if map.len() >= 50 {
            map.clear();
        }
        map.insert(key, (std::time::Instant::now(), results.clone()));
    }
    results
}

pub(crate) fn web_search_uncached(query: &str) -> Vec<SearchResult> {
    let agent = http_agent();
    let url = format!(
        "https://html.duckduckgo.com/html/?q={}",
        percent_encode(query)
    );
    let Some(page) = get_body(&agent, &url, None) else {
        return Vec::new();
    };
    parse_ddg_results(&page)
        .into_iter()
        .filter(|result| is_public_url(&result.url))
        .collect()
}

fn parse_ddg_results(html: &str) -> Vec<SearchResult> {
    let lower = html.to_ascii_lowercase();
    let mut results: Vec<SearchResult> = Vec::new();
    let mut pos = 0;
    while let Some(found) = lower.get(pos..).and_then(|part| part.find("result__a")) {
        let start = pos + found;
        let Some(href_rel) = lower.get(start..).and_then(|part| part.find("href=")) else {
            break;
        };
        let href_start = start + href_rel + 5;
        let Some((href, next)) = attribute_value(html, href_start) else {
            break;
        };
        let Some(gt_rel) = html.get(next..).and_then(|part| part.find('>')) else {
            break;
        };
        let text_start = next + gt_rel + 1;
        let Some(end2) = html.get(text_start..).and_then(|part| part.find("</a>")) else {
            break;
        };
        let title = html_to_text(&html[text_start..text_start + end2]);
        let url = extract_uddg(&href).unwrap_or(href);
        if !title.is_empty() && crate::engine::is_safe_fetch_url(&url) {
            results.push(SearchResult {
                url,
                title,
                snippet: String::new(),
                score: 0,
            });
        }
        pos = text_start + end2 + 4;
    }
    let mut snippet_pos = 0;
    let mut idx = 0;
    while let Some(found) = lower
        .get(snippet_pos..)
        .and_then(|part| part.find("result__snippet"))
    {
        let start = snippet_pos + found;
        let Some(gt_rel) = html.get(start..).and_then(|part| part.find('>')) else {
            break;
        };
        let text_start = start + gt_rel + 1;
        let Some(end_rel) = html.get(text_start..).and_then(|part| part.find("</a>")) else {
            break;
        };
        if idx < results.len() {
            results[idx].snippet = html_to_text(&html[text_start..text_start + end_rel]);
            idx += 1;
        }
        snippet_pos = text_start + end_rel + 4;
    }
    results.truncate(20);
    results
}

fn extract_uddg(href: &str) -> Option<String> {
    let pos = href.find("uddg=")?;
    let start = pos + 5;
    let end = href[start..]
        .find('&')
        .map(|i| start + i)
        .unwrap_or(href.len());
    Some(percent_decode(&href[start..end]))
}

pub(crate) fn autocomplete_uncached(query: &str) -> Vec<String> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .resolver(crate::engine::resolve_socket_addrs)
        .timeout_connect(std::time::Duration::from_secs(2))
        .timeout(std::time::Duration::from_secs(4))
        .build();
    let url = format!(
        "https://duckduckgo.com/ac/?q={}&type=list",
        percent_encode(query)
    );
    let Some(body) = get_body(&agent, &url, None) else {
        return Vec::new();
    };
    let Ok(serde_json::Value::Array(arr)) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Vec::new();
    };
    let Some(second) = arr.get(1) else {
        return Vec::new();
    };
    let values = match second {
        serde_json::Value::Array(a) => Some(a.clone()),
        other => other["value"].as_array().cloned(),
    };
    let mut out = Vec::new();
    if let Some(values) = values {
        for item in values {
            if let Some(s) = item.as_str() {
                out.push(s.to_string());
            }
        }
    }
    out.truncate(6);
    out
}

pub fn autocomplete(query: &str) -> Vec<String> {
    static CACHE: Cache<String> = OnceLock::new();

    if query.trim().is_empty() {
        return Vec::new();
    }
    let key = query.to_lowercase();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some((ts, values)) = map.get(&key)
        && ts.elapsed() < std::time::Duration::from_secs(300)
    {
        return values.clone();
    }

    let out = autocomplete_uncached(query);
    if !out.is_empty()
        && let Ok(mut map) = cache.lock()
    {
        if map.len() >= 50 {
            map.clear();
        }
        map.insert(key, (std::time::Instant::now(), out.clone()));
    }
    out
}

pub struct ImageResult {
    pub image: String,
    pub thumbnail: String,
    pub title: String,
    pub page_url: String,
}

pub fn image_search(query: &str) -> Vec<ImageResult> {
    let agent = http_agent();
    let page_url = format!(
        "https://duckduckgo.com/?q={}&iax=images&ia=images",
        percent_encode(query)
    );
    let Some(page) = get_body(&agent, &page_url, None) else {
        return Vec::new();
    };
    let Some(vqd) = extract_vqd(&page) else {
        return Vec::new();
    };
    let api_url = format!(
        "https://duckduckgo.com/i.js?l=us-en&o=json&q={}&vqd={}&f=,,,&p=1",
        percent_encode(query),
        percent_encode(&vqd)
    );
    let Some(body) = get_body(&agent, &api_url, Some(&page_url)) else {
        return Vec::new();
    };
    parse_ddg_images(&body)
        .into_iter()
        .filter(|item| {
            is_public_url(&item.image)
                && (item.page_url.is_empty() || is_public_url(&item.page_url))
        })
        .map(|mut item| {
            if !item.thumbnail.is_empty() && !is_public_url(&item.thumbnail) {
                item.thumbnail.clear();
            }
            item
        })
        .collect()
}

fn parse_ddg_images(body: &str) -> Vec<ImageResult> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(serde_json::Value::Array(items)) = map.get("results") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for v in items {
        let image = v["image"].as_str().unwrap_or("").to_string();
        let mut thumbnail = v["thumbnail"].as_str().unwrap_or("").to_string();
        let title = decode_entities(v["title"].as_str().unwrap_or(""));
        let page_url = v["url"].as_str().unwrap_or("").to_string();
        if !crate::engine::is_safe_fetch_url(&image)
            || (!page_url.is_empty() && !crate::engine::is_safe_fetch_url(&page_url))
        {
            continue;
        }
        if !thumbnail.is_empty() && !crate::engine::is_safe_fetch_url(&thumbnail) {
            thumbnail.clear();
        }
        if !image.is_empty() {
            out.push(ImageResult {
                image,
                thumbnail,
                title,
                page_url,
            });
        }
        if out.len() >= 24 {
            break;
        }
    }
    out
}

pub fn images_to_json(images: &[ImageResult]) -> String {
    let arr: Vec<serde_json::Value> = images
        .iter()
        .map(|i| {
            serde_json::json!({
                "image": i.image.clone(),
                "thumbnail": i.thumbnail.clone(),
                "title": i.title.clone(),
                "page_url": i.page_url.clone(),
            })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

#[derive(Clone)]
pub struct VideoResult {
    pub id: String,
    pub title: String,
    pub url: String,
    pub thumbnail: String,
    pub duration: String,
    pub uploader: String,
    pub views: String,
    pub source: String,
}

fn domain_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split('/').next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// Поиск подстроки с безопасной позицией (None вместо паники на границе).
fn find_from(s: &str, pos: usize, pat: &str) -> Option<usize> {
    s.get(pos..).and_then(|sub| sub.find(pat)).map(|f| pos + f)
}

/// Безопасная позиция границы символа (lowercase может менять длину строки).
fn cb(s: &str, i: usize) -> usize {
    let mut i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn is_direct_media_url(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    if url.scheme() != "http" && url.scheme() != "https" {
        return false;
    }
    let path = url.path().to_ascii_lowercase();
    path.ends_with(".mp4") || path.ends_with(".webm")
}

/// Извлечение видео из HTML страницы сайта из веб-выдачи.
fn extract_videos_from_page(page: &str, page_url: &str, fallback_title: &str) -> Vec<VideoResult> {
    let lower = page.to_ascii_lowercase();
    let source = domain_of(page_url);
    let mut title = meta_content(page, "og:title");
    if title.is_empty() {
        title = extract_title(page);
    }
    if title.is_empty() {
        title = fallback_title.to_string();
    }
    let thumb = meta_content(page, "og:image");
    let mut out: Vec<VideoResult> = Vec::new();

    let mut push = |id: String, url: String, thumbnail: String| {
        if out.len() >= 4 || !crate::engine::is_safe_fetch_url(&url) {
            return;
        }
        let thumbnail = if !thumbnail.is_empty() && !crate::engine::is_safe_fetch_url(&thumbnail) {
            String::new()
        } else {
            thumbnail
        };
        out.push(VideoResult {
            id,
            title: title.clone(),
            url,
            thumbnail,
            duration: String::new(),
            uploader: source.clone(),
            views: String::new(),
            source: source.clone(),
        });
    };

    for marker in ["youtube.com/embed/", "youtube-nocookie.com/embed/"] {
        let mut pos = 0;
        while let Some(found) = find_from(&lower, pos, marker) {
            let start = cb(page, found + marker.len());
            let id: String = page[start..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if id.len() >= 6 {
                let thumbnail = if thumb.is_empty() {
                    format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", id)
                } else {
                    thumb.clone()
                };
                push(
                    id.clone(),
                    format!("https://www.youtube.com/watch?v={}", id),
                    thumbnail,
                );
            }
            pos = start + id.len().max(1);
        }
    }

    for (marker, make_url) in [
        ("player.vimeo.com/video/", "https://vimeo.com/"),
        ("rutube.ru/play/embed/", "https://rutube.ru/video/"),
    ] {
        let mut pos = 0;
        while let Some(found) = find_from(&lower, pos, marker) {
            let start = cb(page, found + marker.len());
            let id: String = page[start..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !id.is_empty() {
                push(id.clone(), format!("{}{}", make_url, id), thumb.clone());
            }
            pos = start + id.len().max(1);
        }
    }

    let mut pos = 0;
    while let Some(found) = find_from(&lower, pos, "http") {
        let start = cb(page, found);
        let end = cb(
            page,
            page[start..]
                .find(['"', '\'', '<', '>', ' ', '\\'])
                .map(|i| start + i)
                .unwrap_or(page.len()),
        );
        let candidate = &page[start..end];
        if is_direct_media_url(candidate) {
            push(String::new(), candidate.to_string(), thumb.clone());
        }
        pos = end.max(start + 4);
    }

    out
}

fn collect_pages(results: &[SearchResult], take: usize) -> Vec<(String, String)> {
    results
        .iter()
        .filter(|r| !r.url.contains("youtube.com") && !r.url.contains("youtu.be"))
        .take(take)
        .map(|r| (r.url.clone(), r.title.clone()))
        .collect()
}

/// Параллельно открывает страницы сайтов и собирает видео с них.
fn extract_from_pages(pages: Vec<(String, String)>) -> Vec<VideoResult> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        for (url, title) in pages {
            let tx = tx.clone();
            s.spawn(move || {
                if !crate::engine::is_safe_fetch_url(&url) {
                    return;
                }
                let agent = ureq::AgentBuilder::new()
                    .redirects(0)
                    .resolver(crate::engine::resolve_socket_addrs)
                    .timeout_connect(std::time::Duration::from_secs(3))
                    .timeout(std::time::Duration::from_secs(5))
                    .build();
                if let Some(page) = get_body(&agent, &url, None) {
                    let _ = tx.send(extract_videos_from_page(&page, &url, &title));
                }
            });
        }
    });
    drop(tx);
    let mut out = Vec::new();
    for videos in rx.iter() {
        out.extend(videos);
    }
    out
}

/// Fallback: видео-выдача DuckDuckGo (любые платформы, не только YouTube).
fn ddg_videos(query: &str) -> Vec<VideoResult> {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .resolver(crate::engine::resolve_socket_addrs)
        .timeout_connect(std::time::Duration::from_secs(2))
        .timeout(std::time::Duration::from_secs(4))
        .build();
    let page_url = format!(
        "https://duckduckgo.com/?q={}&iax=videos&ia=videos",
        percent_encode(query)
    );
    let Some(page) = get_body(&agent, &page_url, None) else {
        return Vec::new();
    };
    let Some(vqd) = extract_vqd(&page) else {
        return Vec::new();
    };
    let api_url = format!(
        "https://duckduckgo.com/v.js?l=ru-ru&o=json&q={}&vqd={}",
        percent_encode(query),
        percent_encode(&vqd)
    );
    let Some(body) = get_body(&agent, &api_url, Some(&page_url)) else {
        return Vec::new();
    };
    parse_ddg_videos(&body)
}

fn parse_ddg_videos(body: &str) -> Vec<VideoResult> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let Some(serde_json::Value::Array(items)) = map.get("results") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for v in items {
        let url = v["content"].as_str().unwrap_or("").to_string();
        if !crate::engine::is_safe_fetch_url(&url) {
            continue;
        }
        let id = url
            .split("v=")
            .nth(1)
            .unwrap_or("")
            .split('&')
            .next()
            .unwrap_or("")
            .to_string();
        let views = v["statistics"]["viewCount"]
            .as_u64()
            .map(|n| n.to_string())
            .unwrap_or_default();
        let source = domain_of(&url);
        let thumbnail = v["images"]["medium"].as_str().unwrap_or("").to_string();
        let thumbnail = if !thumbnail.is_empty() && !crate::engine::is_safe_fetch_url(&thumbnail) {
            String::new()
        } else {
            thumbnail
        };
        out.push(VideoResult {
            id,
            title: decode_entities(v["title"].as_str().unwrap_or("")),
            url,
            thumbnail,
            duration: v["duration"].as_str().unwrap_or("").to_string(),
            uploader: decode_entities(v["uploader"].as_str().unwrap_or("")),
            views,
            source,
        });
        if out.len() >= 24 {
            break;
        }
    }
    out
}

fn dedupe_videos(videos: &mut Vec<VideoResult>) {
    let mut seen_url = std::collections::HashSet::new();
    let mut seen_title = std::collections::HashSet::new();
    videos.retain(|v| {
        let title_key = format!("{}|{}", v.source, v.title);
        seen_url.insert(v.url.clone()) && seen_title.insert(title_key)
    });
}

pub fn video_search(query: &str) -> Vec<VideoResult> {
    static CACHE: Cache<VideoResult> = OnceLock::new();
    let key = query.to_lowercase();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some((ts, results)) = map.get(&key)
        && ts.elapsed() < std::time::Duration::from_secs(120)
    {
        return results.clone();
    }
    let results = video_search_uncached(query);
    if !results.is_empty()
        && let Ok(mut map) = cache.lock()
    {
        if map.len() >= 30 {
            map.clear();
        }
        map.insert(key, (std::time::Instant::now(), results.clone()));
    }
    results
}

pub(crate) fn video_search_uncached(query: &str) -> Vec<VideoResult> {
    let video_query = format!("{} видео", query);
    let (tx_web, rx_web) = std::sync::mpsc::channel::<(u8, Vec<SearchResult>)>();
    std::thread::scope(|s| {
        let tx_main = tx_web.clone();
        s.spawn(move || {
            let _ = tx_main.send((0, web_search_uncached(query)));
        });
        let tx_video = tx_web.clone();
        s.spawn(move || {
            let _ = tx_video.send((1, web_search_uncached(&video_query)));
        });
    });
    drop(tx_web);
    let mut pages = Vec::new();
    for (which, results) in rx_web.iter() {
        if which == 0 {
            pages.extend(collect_pages(&results, 4));
        } else {
            pages.extend(collect_pages(&results, 5));
        }
    }
    let mut videos = extract_from_pages(pages);
    dedupe_videos(&mut videos);
    if videos.is_empty() {
        videos = ddg_videos(query);
        dedupe_videos(&mut videos);
    }
    videos.retain(|video| is_public_url(&video.url));
    for video in &mut videos {
        if !video.thumbnail.is_empty() && !is_public_url(&video.thumbnail) {
            video.thumbnail.clear();
        }
    }
    videos.truncate(24);
    videos
}

pub fn videos_to_json(videos: &[VideoResult]) -> String {
    let arr: Vec<serde_json::Value> = videos
        .iter()
        .map(|v| {
            serde_json::json!({
                "id": v.id.clone(),
                "title": v.title.clone(),
                "url": v.url.clone(),
                "thumbnail": v.thumbnail.clone(),
                "duration": v.duration.clone(),
                "uploader": v.uploader.clone(),
                "views": v.views.clone(),
                "source": v.source.clone(),
            })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ddg_parser_handles_unicode_and_unquoted_urls() {
        let html = "<p>İ</p><a class=\"result__a\" href=\"https://example.com/İ\">Title</a><a class=\"result__snippet\">Snippet</a><a class=\"result__a\" href=https://example.com/next>Next</a>";
        let results = parse_ddg_results(html);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].title, "Title");
        assert_eq!(results[0].snippet, "Snippet");
        assert_eq!(results[1].url, "https://example.com/next");
    }

    #[test]
    fn malformed_unicode_attributes_do_not_panic() {
        let _ = parse_ddg_results("<a class=\"result__a\" href=İ>Title</a>");
        let _ = extract_videos_from_page(
            "<meta content=İ><p>https://example.com/İ.mp4</p>",
            "https://example.com/",
            "fallback",
        );
    }

    #[test]
    fn direct_media_urls_accept_query_strings_and_fragments() {
        let page = r#"<video src="https://example.com/movie.mp4?token=abc"></video><video src="https://example.com/movie.webm#t=1"></video>"#;
        let videos = extract_videos_from_page(page, "https://example.com/", "fallback");
        assert_eq!(videos.len(), 2);
        assert!(
            videos
                .iter()
                .any(|video| video.url.contains("movie.mp4?token=abc"))
        );
        assert!(
            videos
                .iter()
                .any(|video| video.url.contains("movie.webm#t=1"))
        );
    }

    #[test]
    fn direct_media_urls_require_an_http_media_path() {
        assert!(is_direct_media_url(
            "https://example.com/movie.MP4?download=1"
        ));
        assert!(!is_direct_media_url("https://example.com/movie.mp4.exe"));
        assert!(!is_direct_media_url("file:///tmp/movie.mp4"));
    }

    #[test]
    fn result_policy_rejects_non_public_literal_urls() {
        assert!(!is_public_url(""));
        assert!(!is_public_url("http://127.0.0.1:8080/admin"));
        assert!(!is_public_url("http://100.64.0.1/file"));
        assert!(is_public_url("https://8.8.8.8/"));
    }
}
