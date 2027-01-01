//! Низкоуровневые помощники для разбора HTML и URL-кодирования.

pub fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(b) = u8::from_str_radix(hex, 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&hellip;", "…")
        .replace("&laquo;", "«")
        .replace("&raquo;", "»")
        .replace("&amp;", "&")
}

#[cfg(test)]
pub fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn remove_element(html: &str, tag: &str) -> String {
    let open = format!("<{}", tag);
    let close = format!("</{}>", tag);
    let mut result = html.to_string();
    loop {
        let lower = result.to_ascii_lowercase();
        let Some(start) = lower.find(&open) else {
            break;
        };
        let Some(gt_rel) = lower[start..].find('>') else {
            break;
        };
        let content_start = start + gt_rel + 1;
        let Some(end_rel) = lower[content_start..].find(&close) else {
            break;
        };
        let end = content_start + end_rel + close.len();
        result.replace_range(start..end, " ");
    }
    result
}

pub fn html_to_text(html: &str) -> String {
    let mut s = html.to_string();
    s = remove_element(&s, "script");
    s = remove_element(&s, "style");
    s = remove_element(&s, "noscript");
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ => {
                if !in_tag {
                    out.push(c);
                }
            }
        }
    }
    decode_entities(&out)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn extract_title(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    if let Some(start) = lower.find("<title")
        && let Some(gt) = lower[start..].find('>')
    {
        let content_start = start + gt + 1;
        if let Some(end) = lower[content_start..].find("</title>") {
            return decode_entities(html[content_start..content_start + end].trim());
        }
    }
    String::new()
}

/// Безопасная позиция границы символа.
fn cb(s: &str, i: usize) -> usize {
    let mut i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub(crate) fn attribute_value(segment: &str, start: usize) -> Option<(String, usize)> {
    let rest = segment.get(start..)?;
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let value_start = start + quote.len_utf8();
        let value = segment.get(value_start..)?;
        let end = value.find(quote)?;
        let next = value_start + end + quote.len_utf8();
        Some((decode_entities(value[..end].trim()), next))
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest.len());
        Some((decode_entities(rest[..end].trim()), start + end))
    }
}

/// Значение content из meta-тега вроде <meta property="og:image" content="...">.
pub fn meta_content(html: &str, key: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(found) = lower
        .get(pos..)
        .and_then(|sub| sub.find(key))
        .map(|f| pos + f)
    {
        let start = cb(html, pos + found);
        let tag_end = cb(
            html,
            lower[start..].find('>').map(|i| start + i).unwrap_or(start),
        );
        let segment = &html[start..tag_end];
        if let Some(cpos) = segment.to_ascii_lowercase().find("content=")
            && let Some((value, _)) = attribute_value(segment, cpos + 8)
        {
            return value;
        }
        pos = start + key.len();
    }
    String::new()
}

pub fn extract_links(html: &str, base: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut links = Vec::new();
    for quote in ['"', '\''] {
        let pattern = format!("href={}", quote);
        let mut pos = 0;
        while let Some(found) = lower[pos..].find(&pattern) {
            let start = pos + found + pattern.len();
            let Some(end_rel) = html[start..].find(quote) else {
                break;
            };
            let url = html[start..start + end_rel].trim();
            if let Some(abs) = absolutize(url, base) {
                links.push(abs);
            }
            pos = start + end_rel + 1;
        }
    }
    links
}

pub fn absolutize(url: &str, base: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty()
        || url.starts_with('#')
        || url.starts_with("javascript:")
        || url.starts_with("mailto:")
    {
        return None;
    }
    let base = url::Url::parse(base).ok()?;
    let joined = base.join(url).ok()?;
    if !crate::engine::is_external_http(joined.as_str()) {
        return None;
    }
    Some(joined.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_urls_and_escapes_html() {
        assert_eq!(
            absolutize("../about", "https://example.com/guide/index.html"),
            Some("https://example.com/about".to_string())
        );
        assert_eq!(escape_html("<&\""), "&lt;&amp;&quot;");
        assert!(absolutize("file:///etc/passwd", "https://example.com/").is_none());
        assert!(
            absolutize(
                "http://127.0.0.1:18765/api/settings",
                "https://example.com/"
            )
            .is_none()
        );
    }

    #[test]
    fn decodes_common_search_entities() {
        assert_eq!(
            decode_entities("Rust &mdash; &laquo;fast&raquo; &amp; safe"),
            "Rust — «fast» & safe"
        );
    }

    #[test]
    fn unicode_before_markup_preserves_offsets() {
        let html = "<p>İ</p><title>Example</title><meta property=\"og:image\" content=\"https://example.com/a.png\"><a href=\"https://example.com/next\">next</a>";
        assert_eq!(extract_title(html), "Example");
        assert_eq!(meta_content(html, "og:image"), "https://example.com/a.png");
        assert_eq!(
            extract_links(html, "https://example.com/base"),
            vec!["https://example.com/next".to_string()]
        );
    }

    #[test]
    fn meta_values_handle_unicode_and_unquoted_attributes() {
        let html =
            "<meta property=\"og:image\" content=\"https://example.com/İ.png\"><meta content=İ>";
        assert_eq!(meta_content(html, "og:image"), "https://example.com/İ.png");
        assert_eq!(meta_content("<meta content=İ>", "content"), "İ");
        assert_eq!(meta_content("<meta content=\"\">", "content"), "");
    }
}
