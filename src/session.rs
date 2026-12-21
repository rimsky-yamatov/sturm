//! Session restore: the open tabs are saved to `session.tsv` and reopened on the next start.
//! Restored tabs are loaded lazily, so a big session costs almost nothing at startup.

use std::fs;
use std::io;
use std::path::Path;

use crate::pages;
use crate::tabs::TabModel;

const FILE: &str = "session.tsv";
const MAX_TABS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    pub active: usize,
}

/// Only real pages and Sturm's own pages are worth restoring.
pub fn is_restorable(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://") || pages::route(url).is_some()
}

fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '\t' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Snapshot of the model. `active` indexes into the restorable tabs.
pub fn from_model(model: &TabModel) -> Session {
    let mut tabs = Vec::new();
    let mut active = 0;
    for t in model.tabs() {
        if !is_restorable(&t.url) {
            continue;
        }
        if Some(t.id) == model.active_id() {
            active = tabs.len();
        }
        tabs.push(SessionTab {
            url: pages::display_url(&t.url),
            title: t.title.clone(),
        });
        if tabs.len() == MAX_TABS {
            break;
        }
    }
    Session { tabs, active }
}

pub fn serialize(s: &Session) -> String {
    let mut out = format!("active\t{}\n", s.active);
    for t in &s.tabs {
        out.push_str(&format!("{}\t{}\n", clean(&t.url), clean(&t.title)));
    }
    out
}

/// Tolerant parser: bad lines are skipped and `active` is clamped.
pub fn parse(text: &str) -> Session {
    let mut s = Session::default();
    let mut active = 0usize;
    for (i, line) in text.lines().enumerate() {
        if i == 0 {
            if let Some(n) = line.strip_prefix("active\t") {
                active = n.trim().parse().unwrap_or(0);
                continue;
            }
        }
        let (url, title) = line.split_once('\t').unwrap_or((line, ""));
        if is_restorable(url) && s.tabs.len() < MAX_TABS {
            s.tabs.push(SessionTab {
                url: url.to_string(),
                title: title.to_string(),
            });
        }
    }
    s.active = if s.tabs.is_empty() {
        0
    } else {
        active.min(s.tabs.len() - 1)
    };
    s
}

/// Write atomically (temp file + rename) so a crash never leaves a half-written session.
pub fn save(dir: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    fs::write(&tmp, text)?;
    fs::rename(&tmp, dir.join(FILE))
}

pub fn load(dir: &Path) -> Option<Session> {
    let text = fs::read_to_string(dir.join(FILE)).ok()?;
    let s = parse(&text);
    if s.tabs.is_empty() {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> TabModel {
        let mut m = TabModel::new();
        let a = m.open("https://a.example/", 0);
        m.set_title(a, "A\ttitle".into());
        m.open("about:blank", 0);
        m.open("sturm://history", 0);
        let d = m.open("https://d.example/", 0);
        m.activate(d, 1);
        m
    }

    #[test]
    fn snapshot_skips_blank_pages_and_tracks_active() {
        let s = from_model(&model());
        let urls: Vec<&str> = s.tabs.iter().map(|t| t.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "https://a.example/",
                "sturm://history",
                "https://d.example/"
            ]
        );
        assert_eq!(s.active, 2);
    }

    #[test]
    fn internal_pages_are_saved_in_the_portable_form() {
        let mut m = TabModel::new();
        m.open("http://sturm.history/", 0);
        m.open("https://a.example/", 0);
        let s = from_model(&m);
        assert_eq!(s.tabs[0].url, "sturm://history");
        assert_eq!(s.tabs[1].url, "https://a.example/");
    }

    #[test]
    fn round_trip() {
        let s = from_model(&model());
        let back = parse(&serialize(&s));
        assert_eq!(back.tabs.len(), 3);
        assert_eq!(back.tabs[0].title, "A title");
        assert_eq!(back.active, 2);
        assert_eq!(back.tabs[2], s.tabs[2]);
    }

    #[test]
    fn parser_is_tolerant() {
        let s = parse("active\t99\nhttps://a.example/\tA\njavascript:alert(1)\tx\nnot a url\nhttps://b.example/\n");
        assert_eq!(s.tabs.len(), 2);
        assert_eq!(s.active, 1);
        assert_eq!(s.tabs[1].title, "");
        assert_eq!(parse(""), Session::default());
        assert_eq!(parse("active\tx\nhttps://a.example/\tA").active, 0);
    }

    #[test]
    fn save_and_load() {
        let dir = std::env::temp_dir().join(format!("sturm-test-session-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(load(&dir).is_none());
        save(&dir, &serialize(&from_model(&model()))).unwrap();
        assert_eq!(load(&dir).unwrap().tabs.len(), 3);
        save(&dir, "active\t0\n").unwrap();
        assert!(load(&dir).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tab_count_is_capped() {
        let text: String = (0..MAX_TABS + 20)
            .map(|i| format!("https://x.example/{i}\tt\n"))
            .collect();
        assert_eq!(parse(&text).tabs.len(), MAX_TABS);
    }
}
