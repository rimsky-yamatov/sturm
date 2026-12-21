//! Built-in pages served over the `sturm://` scheme: bookmarks and history.

use crate::downloads::{Download, State};
use crate::store::{Bookmark, HistoryEntry};

/// Escape text for HTML content and attribute values.
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Path segments of a built-in page URL, with the page name first, on every platform:
///
/// * `sturm://history/x` (Linux, and what the page handlers receive everywhere)
/// * `http://sturm.history/x` (what WebView2 shows: it rewrites `sturm://name` to `http://sturm.name`)
/// * `http://sturm.localhost/history/x` (older form, kept for compatibility)
fn segments(url: &str) -> Option<Vec<String>> {
    let (scheme, rest) = url.split_once("://")?;
    let rest = rest.split(['?', '#']).next()?;
    let mut parts = rest
        .split('/')
        .filter(|p| !p.is_empty())
        .map(str::to_ascii_lowercase);
    let host = parts.next()?;
    let mut out = Vec::new();
    match scheme.to_ascii_lowercase().as_str() {
        "sturm" => out.push(host),
        "http" | "https" => {
            let host = host.split(':').next().unwrap_or("");
            let name = host.strip_prefix("sturm.")?;
            if name != "localhost" {
                out.push(name.to_string());
            }
        }
        _ => return None,
    }
    out.extend(parts);
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Which built-in page a URL points to (`history`, `bookmarks` or `downloads`), on every platform.
pub fn route(url: &str) -> Option<&'static str> {
    match segments(url)?.first()?.as_str() {
        "history" => Some("history"),
        "bookmarks" => Some("bookmarks"),
        "downloads" => Some("downloads"),
        _ => None,
    }
}

/// An action requested by the downloads page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Show the folder that holds a finished download.
    OpenFolder(u32),
    /// Empty the list of finished downloads.
    ClearDownloads,
}

/// Parse `sturm://downloads/open?id=3&t=TOKEN` (also in the Windows `http://sturm.downloads/...` form).
/// The token is random per run and only appears inside the downloads page, so other web pages
/// cannot trigger actions by requesting these URLs.
pub fn parse_action(url: &str, token: &str) -> Option<Action> {
    let (_, query) = url.split_once('?')?;
    let query = query.split('#').next().unwrap_or("");
    let segs = segments(url)?;
    if segs.len() != 2 || segs[0] != "downloads" {
        return None;
    }
    let mut id = None;
    let mut ok = false;
    for kv in query.split('&') {
        match kv.split_once('=') {
            Some(("id", v)) => id = v.parse().ok(),
            Some(("t", v)) => ok = !token.is_empty() && v == token,
            _ => {}
        }
    }
    if !ok {
        return None;
    }
    match segs[1].as_str() {
        "open" => id.map(Action::OpenFolder),
        "clear" => Some(Action::ClearDownloads),
        _ => None,
    }
}

/// URL for a built-in page, as the address bar shows it.
pub fn display_url(url: &str) -> String {
    match route(url) {
        Some(name) => format!("sturm://{name}"),
        None => url.to_string(),
    }
}

const STYLE: &str = r#"<meta charset="utf-8"><meta name="color-scheme" content="light dark">
<style>
:root{--bg:#fff;--fg:#1d1d1f;--muted:#6e6e73;--line:#e5e5ea;--link:#0b57d0}
@media (prefers-color-scheme:dark){:root{--bg:#1b1b1d;--fg:#ececee;--muted:#9a9aa0;--line:#333338;--link:#8ab4f8}}
body{margin:0;padding:24px 32px;background:var(--bg);color:var(--fg);font:15px/1.5 system-ui,-apple-system,"Segoe UI","Noto Sans JP","Yu Gothic UI",sans-serif}
h1{font-size:20px;margin:0 0 16px}
ul{list-style:none;margin:0;padding:0;max-width:900px}
li{padding:8px 0;border-bottom:1px solid var(--line);display:flex;gap:12px;align-items:baseline}
button{font:inherit;font-size:12px;padding:2px 10px;border:1px solid var(--line);border-radius:6px;background:transparent;color:var(--fg);cursor:pointer}
a{color:var(--link);text-decoration:none;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
a:hover{text-decoration:underline}
.u{color:var(--muted);font-size:12px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;flex:1;min-width:0}
.t{color:var(--muted);font-size:12px;white-space:nowrap}
.empty{color:var(--muted)}
</style>"#;

fn shell(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"ja\"><head><title>{}</title>{}</head><body><h1>{}</h1>{}</body></html>",
        escape_html(title),
        STYLE,
        escape_html(title),
        body
    )
}

/// Format a unix timestamp (seconds) as `YYYY-MM-DD HH:MM` in UTC.
pub fn format_ts(ts: u64) -> String {
    let days = (ts / 86_400) as i64;
    let secs = ts % 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60
    )
}

fn link(url: &str, title: &str) -> String {
    let shown = if title.trim().is_empty() { url } else { title };
    // Only http(s) links are clickable; anything else is shown as text.
    if url.starts_with("http://") || url.starts_with("https://") {
        format!(
            "<a href=\"{}\">{}</a>",
            escape_html(url),
            escape_html(shown)
        )
    } else {
        escape_html(shown)
    }
}

pub fn history_page(entries: &[&HistoryEntry]) -> String {
    if entries.is_empty() {
        return shell("履歴", "<p class=\"empty\">履歴はまだありません。</p>");
    }
    let items: String = entries
        .iter()
        .map(|e| {
            format!(
                "<li>{}<span class=\"u\">{}</span><span class=\"t\">{} UTC</span></li>",
                link(&e.url, &e.title),
                escape_html(&e.url),
                format_ts(e.ts)
            )
        })
        .collect();
    shell("履歴", &format!("<ul>{items}</ul>"))
}

pub fn downloads_page(items: &[&Download], token: &str) -> String {
    if items.is_empty() {
        return shell(
            "ダウンロード",
            "<p class=\"empty\">ダウンロードはまだありません。</p>",
        );
    }
    let running = items.iter().any(|d| d.state == State::Running);
    let rows: String = items
        .iter()
        .map(|d| {
            let (label, class) = match d.state {
                State::Running => ("ダウンロード中", "t"),
                State::Done => ("完了", "t"),
                State::Failed => ("失敗", "t"),
            };
            let name = d.path.file_name().map_or_else(|| d.url.clone(), |n| n.to_string_lossy().into_owned());
            let open = if d.state == State::Done {
                format!("<button onclick=\"act('open',{})\">フォルダを開く</button>", d.id)
            } else {
                String::new()
            };
            format!(
                "<li><span>{}</span><span class=\"u\">{}</span><span class=\"{class}\">{label} · {} UTC</span>{open}</li>",
                escape_html(&name),
                escape_html(&d.path.to_string_lossy()),
                format_ts(d.ts)
            )
        })
        .collect();
    let clear = if items.iter().any(|d| d.state != State::Running) {
        "<p><button onclick=\"act('clear',0)\">完了した項目を一覧から消す</button></p>"
    } else {
        ""
    };
    let script = format!(
        "<script>const T={};const base=location.href.replace(/[?#].*$/,'').replace(/\\/+$/,'');function act(k,id){{fetch(base+'/'+k+'?id='+id+'&t='+encodeURIComponent(T)).then(()=>{{if(k==='clear')location.reload()}}).catch(()=>{{}})}}</script>",
        crate::json::quote(token)
    );
    let mut page = shell("ダウンロード", &format!("{clear}<ul>{rows}</ul>{script}"));
    if running {
        // Refresh while something is still downloading.
        page = page.replacen(
            "<head>",
            "<head><meta http-equiv=\"refresh\" content=\"2\">",
            1,
        );
    }
    page
}

pub fn bookmarks_page(bookmarks: &[Bookmark]) -> String {
    if bookmarks.is_empty() {
        return shell(
            "ブックマーク",
            "<p class=\"empty\">ブックマークはまだありません。アドレスバーの ☆ か Ctrl+D で追加できます。</p>",
        );
    }
    let items: String = bookmarks
        .iter()
        .map(|b| {
            format!(
                "<li>{}<span class=\"u\">{}</span></li>",
                link(&b.url, &b.title),
                escape_html(&b.url)
            )
        })
        .collect();
    shell("ブックマーク", &format!("<ul>{items}</ul>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_on_all_platform_shapes() {
        assert_eq!(route("sturm://history"), Some("history"));
        assert_eq!(route("sturm://bookmarks/"), Some("bookmarks"));
        assert_eq!(route("http://sturm.localhost/history"), Some("history"));
        assert_eq!(route("http://sturm.history/"), Some("history"));
        assert_eq!(route("http://sturm.bookmarks"), Some("bookmarks"));
        assert_eq!(route("http://sturm.downloads:80/"), Some("downloads"));
        assert_eq!(route("http://sturm.other/"), None);
        assert_eq!(route("http://example.com/sturm.history"), None);
        assert_eq!(
            route("https://sturm.localhost/bookmarks?x=1"),
            Some("bookmarks")
        );
        assert_eq!(route("sturm://downloads"), Some("downloads"));
        assert_eq!(route("sturm://other"), None);
        assert_eq!(route("https://example.com/history"), None);
        assert_eq!(route("about:blank"), None);
    }

    #[test]
    fn display_url_normalizes_internal_pages() {
        assert_eq!(
            display_url("http://sturm.localhost/history"),
            "sturm://history"
        );
        assert_eq!(display_url("https://example.com/"), "https://example.com/");
    }

    #[test]
    fn html_is_escaped() {
        let e = HistoryEntry {
            ts: 0,
            url: "https://x.example/?a=1&b=<2>".into(),
            title: "<script>alert(1)</script>".into(),
        };
        let page = history_page(&[&e]);
        assert!(!page.contains("<script>alert"));
        assert!(page.contains("&lt;script&gt;"));
        assert!(page.contains("a=1&amp;b=&lt;2&gt;"));
    }

    #[test]
    fn non_http_urls_are_not_links() {
        let b = Bookmark {
            url: "javascript:alert(1)".into(),
            title: "x".into(),
        };
        let page = bookmarks_page(&[b]);
        assert!(!page.contains("href=\"javascript"));
    }

    #[test]
    fn downloads_page_escapes_and_refreshes_while_running() {
        use std::path::PathBuf;
        let d = Download {
            id: 1,
            url: "https://x.example/a".into(),
            path: PathBuf::from("/d/<b>.zip"),
            state: State::Running,
            ts: 0,
        };
        let page = downloads_page(&[&d], "tok");
        assert!(page.contains("&lt;b&gt;.zip"));
        assert!(page.contains("http-equiv=\"refresh\""));
        let done = Download {
            state: State::Done,
            ..d
        };
        assert!(!downloads_page(&[&done], "tok").contains("refresh"));
        assert!(downloads_page(&[&done], "tok").contains("フォルダを開く"));
        assert!(downloads_page(&[&done], "a</script>").contains("\\u003c/script>"));
        assert!(downloads_page(&[], "t").contains("ダウンロードはまだありません"));
    }

    #[test]
    fn actions_need_the_token_and_the_exact_path() {
        let t = "abc123";
        assert_eq!(
            parse_action("sturm://downloads/open?id=3&t=abc123", t),
            Some(Action::OpenFolder(3))
        );
        assert_eq!(
            parse_action("sturm://downloads/clear?t=abc123", t),
            Some(Action::ClearDownloads)
        );
        assert_eq!(
            parse_action("http://sturm.localhost/downloads/open?id=7&t=abc123", t),
            Some(Action::OpenFolder(7))
        );
        assert_eq!(
            parse_action("http://sturm.downloads/clear?t=abc123", t),
            Some(Action::ClearDownloads)
        );
        assert_eq!(
            parse_action("http://sturm.history/downloads/clear?t=abc123", t),
            None
        );
        assert_eq!(parse_action("sturm://downloads/open?id=3&t=wrong", t), None);
        assert_eq!(parse_action("sturm://downloads/open?id=3", t), None);
        assert_eq!(
            parse_action("sturm://downloads/open?id=x&t=abc123", t),
            None
        );
        assert_eq!(
            parse_action("sturm://downloads/other?id=3&t=abc123", t),
            None
        );
        assert_eq!(parse_action("sturm://history/open?id=3&t=abc123", t), None);
        assert_eq!(
            parse_action("https://evil.example/downloads/open?id=3&t=abc123", t),
            None
        );
        assert_eq!(parse_action("sturm://downloads/open?id=3&t=", ""), None);
    }

    #[test]
    fn empty_pages_explain_themselves() {
        assert!(history_page(&[]).contains("履歴はまだありません"));
        assert!(bookmarks_page(&[]).contains("ブックマークはまだありません"));
    }

    #[test]
    fn timestamp_formatting() {
        assert_eq!(format_ts(0), "1970-01-01 00:00");
        assert_eq!(format_ts(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(format_ts(1_782_000_000), "2026-06-21 00:00");
    }
}
