//! Ad and tracker blocking: a small, conservative host list.
//!
//! The list is used three ways:
//! * a JavaScript shim injected into every frame (all platforms),
//! * a WebKit content-blocker rule set (Linux, blocks at the network layer),
//! * unit-testable `is_blocked` matching.

use crate::input::host_of;

/// Ad networks and trackers. Suffix-matched on label boundaries.
pub const BLOCKED_HOSTS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "google-analytics.com",
    "adservice.google.com",
    "2mdn.net",
    "amazon-adsystem.com",
    "adnxs.com",
    "adsrvr.org",
    "advertising.com",
    "casalemedia.com",
    "criteo.com",
    "criteo.net",
    "moatads.com",
    "openx.net",
    "outbrain.com",
    "pubmatic.com",
    "quantserve.com",
    "rubiconproject.com",
    "scorecardresearch.com",
    "smartadserver.com",
    "taboola.com",
    "yieldmo.com",
    "zedo.com",
    "hotjar.com",
    "mixpanel.com",
    "segment.io",
    "branch.io",
    "adform.net",
    "bidswitch.net",
    "contextweb.com",
    "lijit.com",
    "media.net",
    "sharethrough.com",
    "teads.tv",
    "tremorhub.com",
    "3lift.com",
    "krxd.net",
    "bluekai.com",
    "demdex.net",
    "everesttech.net",
    "mathtag.com",
    "serving-sys.com",
];

/// Is `host` (or a parent domain of it) on the block list?
pub fn is_blocked(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    BLOCKED_HOSTS
        .iter()
        .any(|b| h == *b || h.strip_suffix(b).is_some_and(|p| p.ends_with('.')))
}

/// Is the host of `url` blocked?
pub fn is_blocked_url(url: &str) -> bool {
    host_of(url).is_some_and(|h| is_blocked(&h))
}

/// The list as a JavaScript array literal.
pub fn js_array() -> String {
    let items: Vec<String> = BLOCKED_HOSTS
        .iter()
        .map(|h| crate::json::quote(h))
        .collect();
    format!("[{}]", items.join(","))
}

/// The list as a WebKit content-blocker JSON rule set (third-party loads only).
pub fn webkit_rules_json() -> String {
    let rules: Vec<String> = BLOCKED_HOSTS
        .iter()
        .map(|h| {
            format!(
                r#"{{"trigger":{{"url-filter":"^[^:]+://+([^:/]+\\.)?{}[:/]","load-type":["third-party"]}},"action":{{"type":"block"}}}}"#,
                h.replace('.', r"\\.")
            )
        })
        .collect();
    format!("[{}]", rules.join(","))
}

/// Chromium `--host-resolver-rules` value that makes every blocked host (and its subdomains)
/// unresolvable. WebView2 is Chromium, so this blocks at the network layer on Windows.
pub fn host_resolver_rules() -> String {
    BLOCKED_HOSTS
        .iter()
        .flat_map(|h| [format!("MAP {h} ~NOTFOUND"), format!("MAP *.{h} ~NOTFOUND")])
        .collect::<Vec<_>>()
        .join(", ")
}

/// Browser arguments for WebView2. Passing arguments replaces wry's defaults, so the default
/// feature switches are repeated here.
pub fn chromium_args() -> String {
    format!(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --test-third-party-cookie-phaseout --host-resolver-rules=\"{}\"",
        host_resolver_rules()
    )
}

/// JavaScript injected at document start in every frame. Best-effort blocking of
/// requests started from script (fetch, XHR, beacons, dynamically added elements).
pub fn shim_js() -> String {
    format!(
        r#"(() => {{
  if (window.__sturmShim) return;
  Object.defineProperty(window, '__sturmShim', {{ value: true }});
  const B = {list};
  const blocked = (u) => {{
    try {{
      const h = new URL(u, location.href).hostname.toLowerCase();
      return B.some((b) => h === b || h.endsWith('.' + b));
    }} catch (e) {{ return false; }}
  }};
  const f = window.fetch;
  if (f) window.fetch = function (i) {{
    const u = typeof i === 'string' ? i : i && i.url;
    if (u && blocked(String(u))) return Promise.reject(new TypeError('Blocked by Sturm'));
    return f.apply(this, arguments);
  }};
  const xo = window.XMLHttpRequest && XMLHttpRequest.prototype.open;
  if (xo) XMLHttpRequest.prototype.open = function (m, u) {{
    if (blocked(String(u))) throw new DOMException('Blocked by Sturm', 'NetworkError');
    return xo.apply(this, arguments);
  }};
  const sb = navigator.sendBeacon;
  if (sb) navigator.sendBeacon = function (u) {{
    if (blocked(String(u))) return false;
    return sb.apply(this, arguments);
  }};
  const guard = (proto) => {{
    const d = Object.getOwnPropertyDescriptor(proto, 'src');
    if (!d || !d.set) return;
    Object.defineProperty(proto, 'src', {{
      get: d.get, enumerable: d.enumerable, configurable: true,
      set(v) {{ if (blocked(String(v))) return; d.set.call(this, v); }},
    }});
  }};
  [HTMLScriptElement, HTMLImageElement, HTMLIFrameElement].forEach((c) => guard(c.prototype));
  const sa = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (n, v) {{
    if (n === 'src' && /^(SCRIPT|IMG|IFRAME)$/.test(this.tagName) && blocked(String(v))) return;
    return sa.apply(this, arguments);
  }};
  new MutationObserver((ms) => {{
    for (const m of ms) for (const n of m.addedNodes) {{
      if (n.nodeType === 1 && /^(SCRIPT|IMG|IFRAME)$/.test(n.tagName) && n.src && blocked(n.src)) n.remove();
    }}
  }}).observe(document, {{ childList: true, subtree: true }});
}})();"#,
        list = js_array()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_on_label_boundaries() {
        assert!(is_blocked("doubleclick.net"));
        assert!(is_blocked("ad.DoubleClick.net"));
        assert!(is_blocked("static.criteo.com."));
        assert!(!is_blocked("notdoubleclick.net"));
        assert!(!is_blocked("doubleclick.net.example.com"));
        assert!(!is_blocked("example.com"));
    }

    #[test]
    fn url_matching() {
        assert!(is_blocked_url(
            "https://securepubads.g.doubleclick.net/x.js"
        ));
        assert!(!is_blocked_url("https://www.google.com/"));
        assert!(!is_blocked_url("about:blank"));
    }

    #[test]
    fn list_has_no_duplicates_or_bad_entries() {
        let mut seen = std::collections::HashSet::new();
        for h in BLOCKED_HOSTS {
            assert!(seen.insert(*h), "duplicate {h}");
            assert!(
                h.contains('.') && !h.starts_with('.') && !h.ends_with('.'),
                "{h}"
            );
            assert_eq!(*h, h.to_ascii_lowercase());
        }
    }

    #[test]
    fn chromium_rules_cover_hosts_and_subdomains() {
        let r = host_resolver_rules();
        assert!(r.starts_with("MAP doubleclick.net ~NOTFOUND, MAP *.doubleclick.net ~NOTFOUND, "));
        assert_eq!(r.matches("~NOTFOUND").count(), BLOCKED_HOSTS.len() * 2);
        assert!(!r.contains('"'));
        let a = chromium_args();
        assert!(a.contains("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"));
        assert!(a.contains("--test-third-party-cookie-phaseout"));
        assert!(a.ends_with('"') && a.contains("--host-resolver-rules=\"MAP "));
    }

    #[test]
    fn generated_snippets_are_well_formed() {
        let js = js_array();
        assert!(js.starts_with("[\"") && js.ends_with("\"]"));
        let rules = webkit_rules_json();
        assert!(rules.starts_with("[{") && rules.ends_with("}]"));
        assert!(rules.contains(r#"doubleclick\\.net"#));
        assert!(shim_js().contains("doubleclick.net"));
    }
}
