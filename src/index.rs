//! Локальный индекс страниц, краулер и ранжирование.

use std::collections::{HashSet, VecDeque};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

static CRAWLER_RUNNING: AtomicBool = AtomicBool::new(false);

const MAX_INDEX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_DOCUMENT_URL_BYTES: usize = 2 * 1024;
const MAX_DOCUMENT_TITLE_BYTES: usize = 4 * 1024;
const MAX_DOCUMENT_TEXT_BYTES: usize = 64 * 1024;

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

struct CrawlerGuard;

impl Drop for CrawlerGuard {
    fn drop(&mut self) {
        CRAWLER_RUNNING.store(false, Ordering::SeqCst);
    }
}

use crate::html;

pub struct Document {
    pub url: String,
    pub title: String,
    pub text: String,
}

#[derive(Clone)]
pub struct SearchResult {
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub score: u32,
}

pub struct SearchIndex {
    docs: Vec<Document>,
    max_docs: usize,
}

impl SearchIndex {
    pub fn new() -> Self {
        Self {
            docs: Vec::new(),
            max_docs: 500,
        }
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn clear(&mut self) {
        self.docs.clear();
        self.docs.extend(builtin_articles());
    }

    pub fn index(&mut self, mut doc: Document) {
        truncate_utf8(&mut doc.url, MAX_DOCUMENT_URL_BYTES);
        truncate_utf8(&mut doc.title, MAX_DOCUMENT_TITLE_BYTES);
        truncate_utf8(&mut doc.text, MAX_DOCUMENT_TEXT_BYTES);
        if doc.url.is_empty() {
            return;
        }
        self.docs.retain(|d| d.url != doc.url);
        self.docs.push(doc);
        if self.docs.len() > self.max_docs {
            let excess = self.docs.len() - self.max_docs;
            self.docs.drain(0..excess);
        }
    }

    fn document_json(document: &Document) -> serde_json::Value {
        serde_json::json!({
            "url": document.url.clone(),
            "title": document.title.clone(),
            "text": document.text.clone(),
        })
    }

    pub fn to_json(&self) -> String {
        let arr: Vec<serde_json::Value> = self.docs.iter().map(Self::document_json).collect();
        serde_json::Value::Array(arr).to_string()
    }

    fn enforce_budget(&mut self) {
        let builtin_urls: HashSet<String> = builtin_articles()
            .iter()
            .map(|document| document.url.clone())
            .collect();
        let mut sizes: Vec<usize> = self
            .docs
            .iter()
            .map(|document| Self::document_json(document).to_string().len())
            .collect();
        loop {
            let serialized_len = 2 + sizes.iter().sum::<usize>() + sizes.len().saturating_sub(1);
            if serialized_len <= MAX_INDEX_FILE_BYTES as usize {
                break;
            }
            let Some(position) = self
                .docs
                .iter()
                .position(|document| !builtin_urls.contains(&document.url))
            else {
                break;
            };
            self.docs.remove(position);
            sizes.remove(position);
        }
    }

    fn load_from_json(&mut self, content: &str) {
        if let Ok(serde_json::Value::Array(arr)) =
            serde_json::from_str::<serde_json::Value>(content)
        {
            for v in arr {
                if let (Some(url), Some(title), Some(text)) =
                    (v["url"].as_str(), v["title"].as_str(), v["text"].as_str())
                {
                    self.index(Document {
                        url: url.to_string(),
                        title: title.to_string(),
                        text: text.to_string(),
                    });
                }
            }
        }
    }

    pub fn find_by_url(&self, url: &str) -> Option<&Document> {
        self.docs.iter().find(|d| d.url == url)
    }

    fn ranked(&self, query: &str, limit: usize) -> Vec<SearchResult> {
        let qtokens = tokens(query);
        if qtokens.is_empty() {
            return Vec::new();
        }
        let query_lower = query.to_lowercase();
        let mut results = Vec::new();
        for doc in &self.docs {
            let Some(score) = document_score(doc, &qtokens, &query_lower) else {
                continue;
            };
            results.push(SearchResult {
                url: doc.url.clone(),
                title: doc.title.clone(),
                snippet: make_snippet(&doc.text, &qtokens),
                score,
            });
        }
        results.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.title.len().cmp(&b.title.len()))
        });
        results.truncate(limit);
        results
    }

    pub fn suggest(&self, query: &str) -> Vec<SearchResult> {
        self.ranked(query, 5)
    }

    pub fn search(&self, query: &str) -> Vec<SearchResult> {
        self.ranked(query, 20)
    }
}

pub fn load_index(path: &str) -> SearchIndex {
    let mut idx = SearchIndex::new();
    if let Some(content) = crate::storage::read_bounded(path, MAX_INDEX_FILE_BYTES) {
        idx.load_from_json(&content);
    }
    for doc in builtin_articles() {
        idx.index(doc);
    }
    idx.enforce_budget();
    idx
}

pub fn save_index(index: &mut SearchIndex, path: &str) {
    index.enforce_budget();
    let json = index.to_json();
    if json.len() > MAX_INDEX_FILE_BYTES as usize {
        eprintln!("Failed to save search index: serialized index exceeds budget");
        return;
    }
    if let Err(error) = crate::storage::write_atomic(path, &json, false) {
        eprintln!("Failed to save search index: {}", error);
    }
}

fn document_score(doc: &Document, qtokens: &[String], query_lower: &str) -> Option<u32> {
    let title_tokens = tokens(&doc.title);
    let url_tokens = tokens(&doc.url);
    let title_lower = doc.title.to_lowercase();
    let url_lower = doc.url.to_lowercase();
    let text_lower = doc.text.to_lowercase();
    let mut score = 0u32;

    for query_token in qtokens {
        let title_exact = title_tokens.iter().any(|token| token == query_token);
        let title_prefix = title_tokens
            .iter()
            .any(|token| token.starts_with(query_token));
        let url_exact = url_tokens.iter().any(|token| token == query_token);
        let url_prefix = url_tokens
            .iter()
            .any(|token| token.starts_with(query_token));
        let text_match = text_lower.contains(query_token.as_str());

        if !title_exact && !title_prefix && !url_exact && !url_prefix && !text_match {
            return None;
        }
        if title_exact {
            score = score.saturating_add(6);
        } else if title_prefix {
            score = score.saturating_add(3);
        }
        if url_exact {
            score = score.saturating_add(2);
        } else if url_prefix {
            score = score.saturating_add(1);
        }
        if text_match {
            score = score.saturating_add(1);
        }
    }

    if title_lower.contains(query_lower) {
        score = score.saturating_add(10);
    }
    if url_lower.contains(query_lower) {
        score = score.saturating_add(5);
    }
    if qtokens.iter().all(|query_token| {
        title_tokens
            .iter()
            .any(|token| token.starts_with(query_token))
    }) {
        score = score.saturating_add(4);
    }
    Some(score)
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect()
}

fn lowercase_with_offsets(text: &str) -> (String, Vec<usize>) {
    let mut lower = String::with_capacity(text.len());
    let mut offsets = Vec::with_capacity(text.len() + 1);
    for (index, character) in text.char_indices() {
        let lowered: String = character.to_lowercase().collect();
        offsets.resize(offsets.len() + lowered.len(), index);
        lower.push_str(&lowered);
    }
    offsets.push(text.len());
    (lower, offsets)
}

fn make_snippet(text: &str, qtokens: &[String]) -> String {
    let (lower, offsets) = lowercase_with_offsets(text);
    let mut pos = None;
    for qt in qtokens {
        if let Some(p) = lower.find(qt.as_str()) {
            let original = offsets.get(p).copied().unwrap_or(text.len());
            pos = Some(match pos {
                Some(old) if old <= original => old,
                _ => original,
            });
        }
    }
    let raw_start = pos.unwrap_or(0).saturating_sub(80);
    let mut start = raw_start;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    let mut end = (start + 320).min(text.len());
    while end > start && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut snippet = text[start..end].to_string();
    if start > 0 {
        snippet = format!("...{}", snippet);
    }
    if end < text.len() {
        snippet.push_str("...");
    }
    snippet
}

pub fn results_to_json(results: &[SearchResult]) -> String {
    let arr: Vec<serde_json::Value> = results
        .iter()
        .filter(|result| {
            result.url.starts_with("ozvyx://article/")
                || crate::engine::is_external_http(&result.url)
        })
        .map(|r| {
            serde_json::json!({
                "url": r.url.clone(),
                "title": r.title.clone(),
                "snippet": r.snippet.clone(),
                "score": r.score,
            })
        })
        .collect();
    serde_json::Value::Array(arr).to_string()
}

#[allow(dead_code)]
pub fn builtin_articles() -> Vec<Document> {
    let articles = [
        (
            "ozvyx-browser",
            "OzvyxBrowser: браузер, написанный на Rust",
            "OzvyxBrowser — экспериментальный браузер, созданный на языке Rust. Интерфейс, поисковая система и краулер написаны с нуля. Браузер работает локально: ваши настройки и индекс хранятся на вашем компьютере и не отправляются сторонним сервисам.",
        ),
        (
            "ozvyx-search",
            "Как устроена поисковая система Ozvyx",
            "Поисковая система Ozvyx состоит из трёх частей: краулера, который обходит сайты и сохраняет их текст, индекса с ранжированием совпадений и страницы результатов. Собственные статьи Ozvyx имеют приоритет в выдаче, поэтому вы всегда видите материал из нашей собственной базы знаний.",
        ),
        (
            "rust-language",
            "Rust: язык системного программирования",
            "Rust уделяет особое внимание безопасности памяти без сборщика мусора. Правила владения и заимствования позволяют компилятору находить ошибки ещё до запуска программы. Именно поэтому OzvyxBrowser написан на Rust.",
        ),
        (
            "search-engines",
            "Как устроены поисковые системы",
            "Любой поисковик проходит три этапа: обход веба краулером, построение индекса и ранжирование результатов по релевантности запросу. Ozvyx использует ту же схему, но индекс содержит как проиндексированные сайты, так и собственные статьи.",
        ),
        (
            "webview",
            "WebView2: встроенный движок веб-страниц",
            "OzvyxBrowser использует WebView2 — компонент Microsoft Edge, встроенный в Windows. Он отвечает за отрисовку HTML, CSS и JavaScript на страницах, а нативная часть браузера общается с ним через безопасный IPC-канал.",
        ),
        (
            "caching",
            "Кэширование и скорость загрузки",
            "Кэширование повторно использованных данных избавляет от лишних запросов и ускоряет работу. OzvyxBrowser сохраняет индекс и настройки на диск, поэтому при повторном запуске браузер восстанавливает состояние мгновенно.",
        ),
        (
            "cpu-efficiency",
            "Экономия процессорного времени",
            "Современный браузер должен быть лёгким. OzvyxBrowser позволяет отключить анимации интерфейса в настройках производительности: без animation и transition рендеринг требует заметно меньше ресурсов процессора.",
        ),
        (
            "animations",
            "Анимации и производительность интерфейса",
            "Анимации делают интерфейс живым, но каждый кадр требует ресурсов. Поэтому в OzvyxBrowser анимации можно выключить одной настройкой: интерфейс останется быстрым и отзывчивым даже на слабом железе.",
        ),
        (
            "dark-themes",
            "Тёмные темы интерфейса",
            "Тёмная тема снижает нагрузку на глаза при работе в условиях слабого освещения и экономит энергию на экранах с OLED-матрицами. В OzvyxBrowser доступны тёмная и светлая темы, переключение происходит мгновенно.",
        ),
        (
            "open-standards",
            "Открытые веб-стандарты",
            "HTML, CSS и JavaScript — открытые стандарты, на которых держится весь веб. OzvyxBrowser следует этим стандартам и не навязывает proprietary-расширения, чтобы страницы открывались так, как задумали их авторы.",
        ),
        (
            "git-basics",
            "Git: контроль версий простыми словами",
            "Git сохраняет историю изменений проекта: коммиты, ветки и слияния. OzvyxBrowser использует Git для отслеживания разработки, а каждая новая возможность попадает в репозиторий отдельным коммитом.",
        ),
        (
            "browser-security",
            "Безопасность в браузере",
            "Безопасность браузера держится на изолированных процессах и проверке содержимого. OzvyxBrowser выполняет собственный код и поиск локально, а внешние страницы обрабатываются изолированным движком WebView2.",
        ),
    ];
    articles
        .iter()
        .map(|(slug, title, text)| Document {
            url: format!("ozvyx://article/{}", slug),
            title: title.to_string(),
            text: text.to_string(),
        })
        .collect()
}

pub fn start_crawler(index: Arc<Mutex<SearchIndex>>, index_path: String) -> bool {
    if CRAWLER_RUNNING.swap(true, Ordering::SeqCst) {
        return false;
    }
    std::thread::spawn(move || {
        let _guard = CrawlerGuard;
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .resolver(crate::engine::resolve_socket_addrs)
            .timeout(std::time::Duration::from_secs(10))
            .build();
        let seeds = [
            "https://doc.rust-lang.org",
            "https://www.openstreetmap.org",
            "https://www.rust-lang.org",
        ];
        let mut queue: VecDeque<(String, u32)> =
            seeds.iter().map(|u| (u.to_string(), 0u32)).collect();
        let mut visited: HashSet<String> = HashSet::new();
        let max_pages = 60;
        while let Some((url, depth)) = queue.pop_front() {
            if visited.len() >= max_pages {
                break;
            }
            if !visited.insert(url.clone()) {
                continue;
            }
            if let Ok((title, text, links)) = fetch_page(&agent, &url) {
                {
                    let mut idx = index.lock().unwrap();
                    idx.index(Document {
                        url: url.clone(),
                        title,
                        text,
                    });
                    if idx.len() % 25 == 0 {
                        save_index(&mut idx, &index_path);
                    }
                }
                if depth < 2 {
                    for link in links {
                        if queue.len() >= max_pages * 2 {
                            break;
                        }
                        if crate::engine::same_origin(&url, &link)
                            && crate::engine::is_safe_fetch_url(&link)
                            && !visited.contains(&link)
                        {
                            queue.push_back((link, depth + 1));
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        if let Ok(mut idx) = index.lock() {
            save_index(&mut idx, &index_path);
        }
    });
    true
}

fn fetch_page(agent: &ureq::Agent, url: &str) -> Result<(String, String, Vec<String>), String> {
    let url = crate::engine::resolve_fetch_url(url)?;
    let response = agent.get(&url).call().map_err(|e| e.to_string())?;
    if response
        .header("Content-Length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0)
        > 2_000_000
    {
        return Err("page too big".to_string());
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(2_000_001)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 2_000_000 {
        return Err("page too big".to_string());
    }
    let page = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let title = html::extract_title(&page);
    let text = html::html_to_text(&page);
    let links = html::extract_links(&page, &url)
        .into_iter()
        .take(200)
        .collect();
    Ok((title, text, links))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(url: &str, title: &str, text: &str) -> Document {
        Document {
            url: url.to_string(),
            title: title.to_string(),
            text: text.to_string(),
        }
    }

    #[test]
    fn search_requires_all_terms_and_ranks_title_matches() {
        let mut index = SearchIndex::new();
        index.index(document(
            "https://rust-lang.org",
            "Rust language",
            "Systems programming and ownership",
        ));
        index.index(document(
            "https://example.com/guide",
            "Programming guide",
            "Rust language and tools",
        ));
        index.index(document(
            "https://example.com/cooking",
            "Cooking",
            "Fresh bread",
        ));

        let results = index.search("rust lang");
        assert!(!results.is_empty());
        assert_eq!(results[0].url, "https://rust-lang.org");
        assert!(index.search("rust cooking").is_empty());
    }

    #[test]
    fn suggestions_search_text_and_prefer_title_matches() {
        let mut index = SearchIndex::new();
        index.index(document(
            "https://example.com/docs",
            "Documentation",
            "Rust ownership guide",
        ));
        index.index(document(
            "https://rust-lang.org",
            "Rust language",
            "Systems programming",
        ));

        let results = index.suggest("rust");
        assert_eq!(results[0].title, "Rust language");
        assert!(
            results
                .iter()
                .any(|result| result.url == "https://example.com/docs")
        );
    }

    #[test]
    fn unicode_snippet_does_not_panic() {
        let text = format!("{} rust", "İ".repeat(200));
        let snippet = make_snippet(&text, &["rust".to_string()]);
        assert!(snippet.contains("rust"));
    }

    #[test]
    fn loaded_index_contains_builtin_articles_and_clear_preserves_them() {
        let path =
            std::env::temp_dir().join(format!("ozvyx-empty-index-{}.json", std::process::id()));
        let mut index = load_index(&path.to_string_lossy());
        assert!(index.find_by_url("ozvyx://article/ozvyx-browser").is_some());
        index.clear();
        assert!(index.find_by_url("ozvyx://article/ozvyx-search").is_some());
    }

    #[test]
    fn document_text_is_bounded_on_utf8_boundaries() {
        let mut index = SearchIndex::new();
        index.index(document(
            "https://example.com/large",
            "Large document",
            &"İ".repeat(MAX_DOCUMENT_TEXT_BYTES),
        ));
        let document = index.find_by_url("https://example.com/large").unwrap();
        assert!(document.text.len() <= MAX_DOCUMENT_TEXT_BYTES);
        assert!(document.text.is_char_boundary(document.text.len()));
    }

    #[test]
    fn index_save_load_respects_serialized_budget() {
        let path =
            std::env::temp_dir().join(format!("ozvyx-index-budget-{}.json", std::process::id()));
        let path_string = path.to_string_lossy().to_string();
        let mut index = SearchIndex::new();
        for i in 0..300 {
            index.index(document(
                &format!("https://example.com/{}", i),
                "Budget test",
                &"x".repeat(MAX_DOCUMENT_TEXT_BYTES),
            ));
        }
        save_index(&mut index, &path_string);
        assert!(std::fs::metadata(&path).unwrap().len() <= MAX_INDEX_FILE_BYTES);
        let loaded = load_index(&path_string);
        assert!(loaded.len() < 300);
        assert!(
            loaded
                .find_by_url("ozvyx://article/ozvyx-browser")
                .is_some()
        );
        let _ = std::fs::remove_file(&path);
    }
}
