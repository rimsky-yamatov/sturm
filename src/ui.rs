//! The browser chrome (tab strip + toolbar) and its keyboard shortcuts.

use crate::json::quote;
use crate::pages::display_url;
use crate::tabs::TabModel;

/// HTML of the tab strip and toolbar.
pub const CHROME_HTML: &str = include_str!("ui.html");

/// Height of the chrome in logical pixels (tab strip 36 + toolbar 40).
pub const CHROME_HEIGHT: u32 = 76;

/// Extra height of the find-in-page bar.
pub const FIND_BAR_HEIGHT: u32 = 36;

/// Height of the chrome, with or without the find bar.
pub fn chrome_height(find_open: bool) -> u32 {
    if find_open {
        CHROME_HEIGHT + FIND_BAR_HEIGHT
    } else {
        CHROME_HEIGHT
    }
}

/// Commands that a web page is allowed to send to the browser (keyboard shortcuts only).
pub const KEY_COMMANDS: &[&str] = &[
    "new",
    "close",
    "focus",
    "reload",
    "bookmark",
    "history",
    "bookmarks",
    "next",
    "prev",
    "back",
    "forward",
    "find",
    "downloads",
];

/// Shortcut capture script, injected into the chrome and every page.
pub const SHORTCUT_JS: &str = r#"(() => {
  if (window !== window.top || !window.ipc) return;
  addEventListener('keydown', (e) => {
    const k = e.key.toLowerCase();
    let c = null;
    if (e.ctrlKey || e.metaKey) {
      if (!e.altKey && !e.shiftKey) {
        if (k === 't') c = 'new';
        else if (k === 'w') c = 'close';
        else if (k === 'l') c = 'focus';
        else if (k === 'r') c = 'reload';
        else if (k === 'd') c = 'bookmark';
        else if (k === 'f') c = 'find';
        else if (k === 'h') c = 'history';
        else if (k === 'j') c = 'downloads';
        else if (k === 'tab' || k === 'pagedown') c = 'next';
        else if (k === 'pageup') c = 'prev';
      } else if (e.shiftKey && !e.altKey) {
        if (k === 'tab') c = 'prev';
        else if (k === 'r') c = 'reload';
        else if (k === 'o') c = 'bookmarks';
      }
    } else if (e.altKey && !e.shiftKey) {
      if (e.key === 'ArrowLeft') c = 'back';
      else if (e.key === 'ArrowRight') c = 'forward';
      else if (k === 'd') c = 'focus';
    } else if (k === 'f5') c = 'reload';
    else if (k === 'f6') c = 'focus';
    if (c) {
      e.preventDefault();
      e.stopPropagation();
      window.ipc.postMessage('key|' + c);
    }
  }, true);
})();"#;

/// JSON state sent to the chrome: tabs, address-bar text and toolbar flags.
pub fn state_json(model: &TabModel, bookmarked: bool, memory: &str, downloads: usize) -> String {
    let active = model.active_id();
    let tabs: Vec<String> = model
        .tabs()
        .iter()
        .map(|t| {
            format!(
                "{{\"id\":{},\"title\":{},\"active\":{},\"loading\":{},\"suspended\":{}}}",
                t.id,
                quote(&t.display_title()),
                Some(t.id) == active,
                t.loading,
                t.suspended
            )
        })
        .collect();
    let (back, fwd) = model
        .active()
        .map_or((false, false), |t| (t.nav.can_back(), t.nav.can_forward()));
    let (url, loading) = match model.active() {
        Some(t) if t.url != "about:blank" => (display_url(&t.url), t.loading),
        Some(t) => (String::new(), t.loading),
        None => (String::new(), false),
    };
    format!(
        "{{\"tabs\":[{}],\"url\":{},\"bookmarked\":{},\"loading\":{},\"back\":{},\"fwd\":{},\"dl\":{},\"mem\":{}}}",
        tabs.join(","),
        quote(&url),
        bookmarked,
        loading,
        back,
        fwd,
        downloads,
        quote(memory)
    )
}

/// Window title for the active tab.
pub fn window_title(model: &TabModel) -> String {
    match model.active() {
        Some(t) => format!("{} - Sturm", t.display_title()),
        None => "Sturm".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_json_shape() {
        let mut m = TabModel::new();
        let a = m.open("https://a.example/", 0);
        m.set_title(a, "A \"quoted\"".into());
        m.set_loading(a, false);
        let b = m.open("sturm://history", 0);
        m.set_loading(b, false);
        let j = state_json(&m, true, "123 MB", 2);
        assert!(
            j.starts_with("{\"tabs\":[{\"id\":1,\"title\":\"A \\\"quoted\\\"\",\"active\":false")
        );
        assert!(j.contains("\"url\":\"sturm://history\""));
        assert!(j.contains("\"bookmarked\":true"));
        assert!(j.ends_with(
            "\"loading\":false,\"back\":false,\"fwd\":false,\"dl\":2,\"mem\":\"123 MB\"}"
        ));
    }

    #[test]
    fn empty_model_is_valid() {
        let j = state_json(&TabModel::new(), false, "", 0);
        assert_eq!(
            j,
            "{\"tabs\":[],\"url\":\"\",\"bookmarked\":false,\"loading\":false,\"back\":false,\"fwd\":false,\"dl\":0,\"mem\":\"\"}"
        );
    }

    #[test]
    fn blank_tab_shows_empty_address_bar() {
        let mut m = TabModel::new();
        m.open("about:blank", 0);
        assert!(state_json(&m, false, "", 0).contains("\"url\":\"\""));
    }

    #[test]
    fn find_bar_adds_height() {
        assert_eq!(chrome_height(false), CHROME_HEIGHT);
        assert_eq!(chrome_height(true), CHROME_HEIGHT + FIND_BAR_HEIGHT);
    }

    #[test]
    fn window_title_uses_active_tab() {
        let mut m = TabModel::new();
        assert_eq!(window_title(&m), "Sturm");
        let a = m.open("https://a.example/", 0);
        m.set_title(a, "Hello".into());
        assert_eq!(window_title(&m), "Hello - Sturm");
    }

    /// Every command the shortcut script can send must be on the whitelist, otherwise the
    /// shortcut silently does nothing inside web pages.
    #[test]
    fn shortcut_script_only_sends_whitelisted_commands() {
        let mut found = 0;
        for part in SHORTCUT_JS.split("c = '").skip(1) {
            let cmd = part.split('\'').next().unwrap();
            if cmd == "null" {
                continue;
            }
            assert!(KEY_COMMANDS.contains(&cmd), "{cmd} is not in KEY_COMMANDS");
            found += 1;
        }
        assert!(found >= KEY_COMMANDS.len());
    }

    #[test]
    fn every_shortcut_command_is_whitelisted() {
        for c in [
            "new",
            "close",
            "focus",
            "reload",
            "bookmark",
            "history",
            "bookmarks",
            "next",
            "prev",
            "back",
            "forward",
            "find",
            "downloads",
        ] {
            assert!(KEY_COMMANDS.contains(&c));
            assert!(SHORTCUT_JS.contains(&format!("c = '{c}'")), "{c}");
        }
    }
}
