//! Address-bar input handling: turn whatever the user typed into a URL.

/// The start page and the page every new tab opens.
pub const HOME_URL: &str = "https://www.google.com/";
const SEARCH_PREFIX: &str = "https://www.google.com/search?q=";

/// Percent-encode a search query (spaces become `+`).
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3 / 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Google search URL for a query.
pub fn search_url(query: &str) -> String {
    format!("{SEARCH_PREFIX}{}", percent_encode(query))
}

/// Resolve address-bar text into a URL to load.
///
/// * empty input opens the home page
/// * `http`, `https`, `file`, `about` and `sturm` URLs are used as typed
/// * things that look like a host name get `https://` (or `http://` for local hosts)
/// * everything else (including `javascript:` and `data:`) becomes a Google search
pub fn resolve(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() {
        return HOME_URL.to_string();
    }
    if s.eq_ignore_ascii_case("about:blank") {
        return "about:blank".to_string();
    }
    if let Some(scheme) = scheme_of(s) {
        if matches!(scheme.as_str(), "http" | "https" | "file" | "sturm") {
            return s.to_string();
        }
        return search_url(s);
    }
    if looks_like_host(s) {
        let (auth, _) = split_authority(s);
        let host = host_only(auth);
        let scheme = if is_local_host(&host) {
            "http"
        } else {
            "https"
        };
        return format!("{scheme}://{s}");
    }
    search_url(s)
}

/// Lower-cased scheme of `scheme://...` input.
fn scheme_of(s: &str) -> Option<String> {
    let idx = s.find("://")?;
    let scheme = &s[..idx];
    if !scheme.is_empty()
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        Some(scheme.to_ascii_lowercase())
    } else {
        None
    }
}

fn split_authority(s: &str) -> (&str, &str) {
    let end = s.find(['/', '?', '#']).unwrap_or(s.len());
    (&s[..end], &s[end..])
}

/// Strip an optional `:port` and IPv6 brackets from an authority.
fn host_only(auth: &str) -> String {
    let auth = auth.rsplit('@').next().unwrap_or(auth);
    if let Some(rest) = auth.strip_prefix('[') {
        return rest.split(']').next().unwrap_or("").to_ascii_lowercase();
    }
    match auth.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => {
            h.to_ascii_lowercase()
        }
        _ => auth.to_ascii_lowercase(),
    }
}

fn valid_port(p: &str) -> bool {
    !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit())
}

fn is_ipv4(h: &str) -> bool {
    let parts: Vec<&str> = h.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 3
                && p.bytes().all(|b| b.is_ascii_digit())
                && p.parse::<u16>().is_ok_and(|n| n <= 255)
        })
}

/// Does the text look like `host[:port][/path]` rather than a search query?
fn looks_like_host(s: &str) -> bool {
    if s.chars().any(|c| c.is_whitespace() || c == '@') {
        return false;
    }
    let (auth, _) = split_authority(s);
    if auth.is_empty() {
        return false;
    }
    if let Some(rest) = auth.strip_prefix('[') {
        return rest.contains(']');
    }
    let (host, port) = match auth.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (auth, None),
    };
    if let Some(p) = port {
        if !valid_port(p) {
            return false;
        }
    }
    if host.eq_ignore_ascii_case("localhost") || is_ipv4(host) {
        return true;
    }
    if !host
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_') || !c.is_ascii())
    {
        return false;
    }
    if host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }
    match host.rsplit_once('.') {
        Some((_, tld)) => {
            tld.chars().count() >= 2
                && tld
                    .chars()
                    .all(|c| c.is_alphabetic() || c == '-' || c.is_ascii_digit())
                && tld.chars().any(|c| c.is_alphabetic())
        }
        None => false,
    }
}

/// Lower-cased host of an absolute URL (no userinfo, port or IPv6 brackets).
pub fn host_of(url: &str) -> Option<String> {
    let idx = url.find("://")?;
    let (auth, _) = split_authority(&url[idx + 3..]);
    let host = host_only(auth);
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// Hosts that are served over plain `http://` by default (local networks).
pub fn is_local_host(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h == "::1" {
        return true;
    }
    if is_ipv4(&h) {
        let o: Vec<u16> = h.split('.').filter_map(|p| p.parse().ok()).collect();
        return o[0] == 127
            || o[0] == 10
            || (o[0] == 192 && o[1] == 168)
            || (o[0] == 172 && (16..=31).contains(&o[1]))
            || (o[0] == 169 && o[1] == 254);
    }
    h.starts_with("fe80:")
        || h.starts_with("fc") && h.contains(':')
        || h.starts_with("fd") && h.contains(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_opens_home() {
        assert_eq!(resolve(""), HOME_URL);
        assert_eq!(resolve("   "), HOME_URL);
    }

    #[test]
    fn full_urls_are_kept() {
        assert_eq!(
            resolve("https://example.com/a?b=c"),
            "https://example.com/a?b=c"
        );
        assert_eq!(resolve("http://example.com"), "http://example.com");
        assert_eq!(resolve("sturm://history"), "sturm://history");
        assert_eq!(resolve("about:blank"), "about:blank");
    }

    #[test]
    fn bare_hosts_default_to_https() {
        assert_eq!(resolve("example.com"), "https://example.com");
        assert_eq!(resolve("nodejs.org/en/docs"), "https://nodejs.org/en/docs");
        assert_eq!(resolve("foo.co.jp:8443/x"), "https://foo.co.jp:8443/x");
    }

    #[test]
    fn local_hosts_default_to_http() {
        assert_eq!(resolve("localhost:3000"), "http://localhost:3000");
        assert_eq!(resolve("127.0.0.1:8080/x"), "http://127.0.0.1:8080/x");
        assert_eq!(resolve("192.168.1.10"), "http://192.168.1.10");
        assert_eq!(resolve("nas.local"), "http://nas.local");
    }

    #[test]
    fn everything_else_is_a_google_search() {
        assert_eq!(resolve("rust"), "https://www.google.com/search?q=rust");
        assert_eq!(
            resolve("what is rust"),
            "https://www.google.com/search?q=what+is+rust"
        );
        assert_eq!(
            resolve("東京 天気"),
            "https://www.google.com/search?q=%E6%9D%B1%E4%BA%AC+%E5%A4%A9%E6%B0%97"
        );
    }

    #[test]
    fn dangerous_schemes_become_searches() {
        assert!(resolve("javascript:alert(1)").starts_with("https://www.google.com/search?q="));
        assert!(resolve("data:text/html,<b>x</b>").starts_with("https://www.google.com/search?q="));
        assert!(resolve("ftp://example.com/x").starts_with("https://www.google.com/search?q="));
    }

    #[test]
    fn host_extraction() {
        assert_eq!(
            host_of("https://User:pw@Example.COM:8443/a").as_deref(),
            Some("example.com")
        );
        assert_eq!(host_of("http://[::1]:80/").as_deref(), Some("::1"));
        assert_eq!(host_of("about:blank"), None);
        assert_eq!(host_of("https:///x"), None);
    }

    #[test]
    fn local_host_detection() {
        for h in [
            "localhost",
            "a.localhost",
            "127.0.0.1",
            "10.1.2.3",
            "172.20.0.1",
            "169.254.1.1",
            "printer.local",
            "::1",
        ] {
            assert!(is_local_host(h), "{h}");
        }
        for h in [
            "example.com",
            "172.32.0.1",
            "8.8.8.8",
            "localhost.example.com",
        ] {
            assert!(!is_local_host(h), "{h}");
        }
    }

    #[test]
    fn percent_encoding() {
        assert_eq!(percent_encode("a b&c=d"), "a+b%26c%3Dd");
        assert_eq!(percent_encode("~-_."), "~-_.");
    }
}
