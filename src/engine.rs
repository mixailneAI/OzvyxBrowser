use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use url::Url;

const LOCAL_API_PORT: u16 = 18765;

fn parse_http_url(value: &str) -> Option<Url> {
    if value.chars().any(|c| c.is_control()) {
        return None;
    }
    let url = Url::parse(value).ok()?;
    if url.scheme() == "http" || url.scheme() == "https" {
        Some(url)
    } else {
        None
    }
}

fn is_loopback_host(host: &str) -> bool {
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host)
        .trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => ip.is_loopback(),
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip
                    .to_ipv4_mapped()
                    .map(|mapped| mapped.is_loopback())
                    .unwrap_or(false)
        }
        Err(_) => false,
    }
}

fn is_local_api_parsed(url: &Url) -> bool {
    url.scheme() == "http"
        && is_loopback_host(url.host_str().unwrap_or(""))
        && url.port_or_known_default() == Some(LOCAL_API_PORT)
}

pub fn is_local_api(url: &str) -> bool {
    parse_http_url(url)
        .map(|parsed| is_local_api_parsed(&parsed))
        .unwrap_or(false)
}

pub fn is_external_http(url: &str) -> bool {
    parse_http_url(url)
        .map(|parsed| !is_local_api_parsed(&parsed))
        .unwrap_or(false)
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let o = ip.octets();
            let special_use = o[0] == 0
                || o[0] >= 224
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 192 && o[1] == 88 && o[2] == 99)
                || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113);
            !(special_use
                || ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_broadcast())
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(mapped));
            }
            let s = ip.segments();
            let ipv4_compatible = s[..6].iter().all(|part| *part == 0);
            let special_use = ipv4_compatible
                || (s[0] == 0x0064 && s[1] == 0xff9b)
                || (s[0] == 0x0100 && s[1] == 0)
                || (s[0] == 0x2001 && s[1] == 0)
                || (s[0] == 0x2001 && s[1] == 2 && s[2] == 0)
                || (s[0] == 0x2001 && s[1] == 0x0db8)
                || (s[0] == 0x2001 && (s[1] & 0xfff0) == 0x0010)
                || (s[0] == 0x2001 && (s[1] & 0xfff0) == 0x0020)
                || s[0] == 0x2002
                || (s[0] & 0xffc0) == 0xfec0
                || (s[0] == 0x3fff && (s[1] & 0xf000) == 0);
            !(special_use
                || ip.is_loopback()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_unspecified()
                || ip.is_multicast())
        }
    }
}

/// Разрешает сетевые запросы только к публичным HTTP/HTTPS-адресам.
/// Локальные, частные и link-local буквальные IP-адреса блокируются.
pub fn is_safe_fetch_url(value: &str) -> bool {
    let Some(url) = parse_http_url(value) else {
        return false;
    };
    if is_local_api_parsed(&url) {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return false;
    }
    let ip_host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    match ip_host.parse::<IpAddr>() {
        Ok(ip) => is_public_ip(ip),
        Err(_) => true,
    }
}

fn resolve_public_addresses(host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
    let addresses: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|error| format!("DNS resolution failed: {}", error))?
        .collect();
    if addresses.is_empty() {
        return Err("Host resolved to no addresses".to_string());
    }
    if addresses.iter().any(|address| !is_public_ip(address.ip())) {
        return Err("Host resolves to a non-public address".to_string());
    }
    Ok(addresses)
}

/// Проверяет URL и все DNS-адреса хоста перед сетевым запросом.
pub fn resolve_fetch_url(value: &str) -> Result<String, String> {
    let parsed = parse_http_url(value).ok_or_else(|| "Invalid HTTP URL".to_string())?;
    if !is_safe_fetch_url(value) {
        return Err("URL is not publicly fetchable".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Missing host".to_string())?;
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    let port = parsed.port_or_known_default().unwrap_or(80);
    resolve_public_addresses(host, port)?;
    Ok(parsed.to_string())
}

/// Resolver for ureq: validates the exact addresses used for the connection.
pub fn resolve_socket_addrs(netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
    let parsed = Url::parse(&format!("http://{}", netloc))
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Missing host"))?;
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    let port = parsed.port_or_known_default().unwrap_or(80);
    resolve_public_addresses(host, port)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::AddrNotAvailable, error))
}

pub fn is_allowed_navigation_url(url: &str) -> bool {
    parse_http_url(url).is_some()
}

/// Validates a WebView navigation without blocking ordinary intranet sites.
pub fn validate_webview_url(url: &str) -> bool {
    url == "about:blank" || is_local_api(url) || is_external_http(url)
}

pub struct NavigationState {
    allow_internal: AtomicBool,
    current_internal: AtomicBool,
    current_url: Mutex<String>,
}

impl NavigationState {
    pub fn new() -> Self {
        Self {
            allow_internal: AtomicBool::new(true),
            current_internal: AtomicBool::new(true),
            current_url: Mutex::new(String::new()),
        }
    }

    pub fn prepare(&self, url: &str) {
        self.allow_internal
            .store(is_local_api(url), Ordering::SeqCst);
        if let Ok(mut current) = self.current_url.lock() {
            *current = url.to_string();
        }
    }

    pub fn current_url(&self) -> String {
        self.current_url
            .lock()
            .map(|url| url.clone())
            .unwrap_or_default()
    }

    fn mark_current_url(&self, url: &str) {
        if let Ok(mut current) = self.current_url.lock() {
            *current = url.to_string();
        }
    }

    pub fn is_current_internal(&self) -> bool {
        self.current_internal.load(Ordering::SeqCst)
    }

    pub fn allowed(&self, url: &str) -> bool {
        if url == "about:blank" {
            self.mark_current_url(url);
            return true;
        }
        if is_local_api(url) {
            let requested = self.allow_internal.swap(false, Ordering::SeqCst);
            if requested || self.current_internal.load(Ordering::SeqCst) {
                self.current_internal.store(true, Ordering::SeqCst);
                self.mark_current_url(url);
                return true;
            }
            return false;
        }
        if is_external_http(url) {
            self.allow_internal.store(false, Ordering::SeqCst);
            self.current_internal.store(false, Ordering::SeqCst);
            self.mark_current_url(url);
            return true;
        }
        false
    }
}

pub fn same_origin(first: &str, second: &str) -> bool {
    let (Some(first), Some(second)) = (parse_http_url(first), parse_http_url(second)) else {
        return false;
    };
    first.scheme() == second.scheme()
        && first.host_str() == second.host_str()
        && first.port_or_known_default() == second.port_or_known_default()
}

pub fn same_document_url(first: &str, second: &str) -> bool {
    if first == second {
        return true;
    }
    let (Some(first), Some(second)) = (parse_http_url(first), parse_http_url(second)) else {
        return false;
    };
    first.scheme() == second.scheme()
        && first.host_str() == second.host_str()
        && first.port_or_known_default() == second.port_or_known_default()
        && first.path() == second.path()
        && first.query() == second.query()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_control_characters_in_urls() {
        assert!(!is_external_http("https://example.com/\r\n"));
        assert!(is_external_http("https://example.com/page"));
    }

    #[test]
    fn rejects_local_api_urls() {
        assert!(!is_external_http("http://127.0.0.1:18765/start.html"));
        assert!(!is_external_http("http://localhost:18765/api/settings"));
        assert!(!is_external_http("http://localhost.:18765/api/settings"));
        assert!(!is_external_http("http://[::1]:18765/api/settings"));
        assert!(!is_external_http(
            "http://[::ffff:127.0.0.1]:18765/api/settings"
        ));
        assert!(is_external_http("http://127.0.0.1.evil.example:18765/"));
    }

    #[test]
    fn allows_only_http_navigation() {
        assert!(is_allowed_navigation_url("https://example.com/page"));
        assert!(!is_allowed_navigation_url("javascript:alert(1)"));
        assert!(!is_allowed_navigation_url("data:text/html,test"));
        assert!(!is_allowed_navigation_url("file:///etc/passwd"));
    }

    #[test]
    fn compares_origin_without_prefix_tricks() {
        assert!(same_origin(
            "https://example.com/a",
            "https://example.com/b"
        ));
        assert!(!same_origin(
            "https://example.com/a",
            "https://example.com.evil.test/b"
        ));
        assert!(!same_origin(
            "https://example.com/a",
            "http://example.com/b"
        ));
    }

    #[test]
    fn navigation_policy_requires_trust_for_internal_pages() {
        let state = NavigationState::new();
        assert!(state.allowed("http://127.0.0.1:18765/start.html"));
        assert!(state.allowed("http://127.0.0.1:18765/search.html?q=test"));
        assert!(state.allowed("https://example.com/page"));
        assert!(!state.allowed("http://127.0.0.1:18765/settings.html"));
        state.prepare("http://127.0.0.1:18765/start.html");
        assert!(state.allowed("http://127.0.0.1:18765/start.html"));
        assert!(state.allowed("http://127.0.0.1:18765/settings.html"));
        assert!(state.allowed("about:blank"));
    }

    #[test]
    fn fetch_policy_blocks_local_and_private_addresses() {
        assert!(is_safe_fetch_url("https://example.com/page"));
        assert!(!is_safe_fetch_url("http://127.0.0.1:8080/admin"));
        assert!(!is_safe_fetch_url("http://10.0.0.8/admin"));
        assert!(!is_safe_fetch_url("http://169.254.169.254/latest"));
        assert!(!is_safe_fetch_url("http://[::1]:8080/admin"));
        assert!(!is_safe_fetch_url("http://[::ffff:127.0.0.1]:8080/admin"));
        assert!(!is_safe_fetch_url("http://100.64.0.1/"));
        assert!(!is_safe_fetch_url("http://198.18.0.1/"));
        assert!(!is_safe_fetch_url("http://203.0.113.1/"));
        assert!(!is_safe_fetch_url("http://240.0.0.1/"));
        assert!(!is_safe_fetch_url("http://[2001:db8::1]/"));
        assert!(!is_safe_fetch_url("http://[2002::1]/"));
        assert!(!is_safe_fetch_url("http://[fec0::1]/"));
        assert!(!is_safe_fetch_url("http://[feff::1]/"));
        assert!(!is_safe_fetch_url("http://[64:ff9b::7f00:1]/"));
        assert!(!is_safe_fetch_url("http://localhost:8080/admin"));
        assert!(!is_safe_fetch_url("file:///etc/passwd"));
        assert!(is_safe_fetch_url("https://8.8.8.8/"));
        assert!(is_safe_fetch_url("https://[2606:4700:4700::1111]/"));
    }

    #[test]
    fn socket_resolver_rejects_non_public_addresses() {
        assert!(resolve_socket_addrs("127.0.0.1:18765").is_err());
        assert!(resolve_socket_addrs("localhost:18765").is_err());
        assert!(resolve_socket_addrs("10.0.0.8:443").is_err());
        assert!(resolve_socket_addrs("8.8.8.8:443").is_ok());
        assert!(resolve_socket_addrs("not a valid netloc").is_err());
    }

    #[test]
    fn webview_policy_allows_user_navigation_but_not_non_http() {
        assert!(validate_webview_url("about:blank"));
        assert!(validate_webview_url("http://127.0.0.1:18765/start.html"));
        assert!(validate_webview_url("https://8.8.8.8/"));
        assert!(validate_webview_url("http://127.0.0.1:8080/admin"));
        assert!(validate_webview_url("http://100.64.0.1/"));
        assert!(!validate_webview_url("file:///etc/passwd"));
    }
}
