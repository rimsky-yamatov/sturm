//! Bookmarks and history, stored as small tab-separated text files.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const HISTORY_CAP: usize = 5000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub ts: u64,
    pub url: String,
    pub title: String,
}

/// Where Sturm keeps its data on this OS.
pub fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(p) = std::env::var_os("APPDATA") {
            return PathBuf::from(p).join("Sturm");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = std::env::var_os("XDG_DATA_HOME").filter(|p| !p.is_empty()) {
            return PathBuf::from(p).join("sturm");
        }
        if let Some(h) = std::env::var_os("HOME") {
            return PathBuf::from(h).join(".local").join("share").join("sturm");
        }
    }
    std::env::temp_dir().join("sturm")
}

fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c == '\t' || c == '\n' || c == '\r' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct Store {
    dir: Option<PathBuf>,
    bookmarks: Vec<Bookmark>,
    history: Vec<HistoryEntry>,
}

impl Store {
    /// A store that is never written to disk (used by tests and smoke runs).
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Open (and create) the store in `dir`.
    pub fn open(dir: &Path) -> Self {
        let _ = fs::create_dir_all(dir);
        let mut s = Self {
            dir: Some(dir.to_path_buf()),
            ..Self::default()
        };
        if let Ok(text) = fs::read_to_string(dir.join("bookmarks.tsv")) {
            for line in text.lines() {
                if let Some((url, title)) = line.split_once('\t') {
                    s.bookmarks.push(Bookmark {
                        url: url.into(),
                        title: title.into(),
                    });
                }
            }
        }
        if let Ok(text) = fs::read_to_string(dir.join("history.tsv")) {
            for line in text.lines() {
                let mut it = line.splitn(3, '\t');
                if let (Some(ts), Some(url), Some(title)) = (it.next(), it.next(), it.next()) {
                    if let Ok(ts) = ts.parse() {
                        s.history.push(HistoryEntry {
                            ts,
                            url: url.into(),
                            title: title.into(),
                        });
                    }
                }
            }
        }
        if s.history.len() > HISTORY_CAP {
            let drop = s.history.len() - HISTORY_CAP;
            s.history.drain(..drop);
            s.rewrite_history();
        }
        s
    }

    pub fn bookmarks(&self) -> &[Bookmark] {
        &self.bookmarks
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    /// Add or remove a bookmark. Returns whether the URL is bookmarked afterwards.
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        let now = if let Some(i) = self.bookmarks.iter().position(|b| b.url == url) {
            self.bookmarks.remove(i);
            false
        } else {
            let title = if title.trim().is_empty() { url } else { title };
            self.bookmarks.push(Bookmark {
                url: url.into(),
                title: clean(title),
            });
            true
        };
        self.rewrite_bookmarks();
        now
    }

    /// Record a visit. Consecutive visits to the same URL are merged.
    pub fn add_history(&mut self, ts: u64, url: &str, title: &str) {
        if self.history.last().is_some_and(|h| h.url == url) {
            if let Some(last) = self.history.last_mut() {
                if !title.is_empty() {
                    last.title = clean(title);
                }
            }
            return;
        }
        let entry = HistoryEntry {
            ts,
            url: url.into(),
            title: clean(title),
        };
        if let Some(dir) = &self.dir {
            if let Ok(mut f) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("history.tsv"))
            {
                let _ = writeln!(f, "{}\t{}\t{}", entry.ts, entry.url, entry.title);
            }
        }
        self.history.push(entry);
    }

    /// Newest first.
    pub fn recent_history(&self, n: usize) -> Vec<&HistoryEntry> {
        self.history.iter().rev().take(n).collect()
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.rewrite_history();
    }

    /// Most visited hosts, most visited first (used for DNS warm-up).
    pub fn top_hosts(&self, n: usize) -> Vec<String> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for h in &self.history {
            if let Some(host) = crate::input::host_of(&h.url) {
                match counts.iter_mut().find(|(k, _)| *k == host) {
                    Some((_, c)) => *c += 1,
                    None => counts.push((host, 1)),
                }
            }
        }
        counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        counts.into_iter().take(n).map(|(h, _)| h).collect()
    }

    fn rewrite_bookmarks(&self) {
        if let Some(dir) = &self.dir {
            let text: String = self
                .bookmarks
                .iter()
                .map(|b| format!("{}\t{}\n", b.url, b.title))
                .collect();
            let _ = fs::write(dir.join("bookmarks.tsv"), text);
        }
    }

    fn rewrite_history(&self) {
        if let Some(dir) = &self.dir {
            let text: String = self
                .history
                .iter()
                .map(|h| format!("{}\t{}\t{}\n", h.ts, h.url, h.title))
                .collect();
            let _ = fs::write(dir.join("history.tsv"), text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("sturm-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn bookmarks_toggle_and_persist() {
        let dir = temp("bm");
        {
            let mut s = Store::open(&dir);
            assert!(s.toggle_bookmark("https://a.example/", "A\tsite"));
            assert!(s.toggle_bookmark("https://b.example/", ""));
            assert!(s.is_bookmarked("https://a.example/"));
            assert!(!s.toggle_bookmark("https://b.example/", "B"));
        }
        let s = Store::open(&dir);
        assert_eq!(s.bookmarks().len(), 1);
        assert_eq!(s.bookmarks()[0].title, "A site");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_merges_repeats_and_persists() {
        let dir = temp("hist");
        {
            let mut s = Store::open(&dir);
            s.add_history(1, "https://a.example/", "");
            s.add_history(2, "https://a.example/", "A");
            s.add_history(3, "https://b.example/", "B");
        }
        let s = Store::open(&dir);
        let r = s.recent_history(10);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].url, "https://b.example/");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_is_capped_on_open() {
        let dir = temp("cap");
        fs::create_dir_all(&dir).unwrap();
        let text: String = (0..HISTORY_CAP + 50)
            .map(|i| format!("{i}\thttps://x.example/{i}\tt\n"))
            .collect();
        fs::write(dir.join("history.tsv"), text).unwrap();
        let s = Store::open(&dir);
        assert_eq!(s.recent_history(usize::MAX).len(), HISTORY_CAP);
        assert_eq!(s.recent_history(1)[0].ts as usize, HISTORY_CAP + 49);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn top_hosts_orders_by_visits() {
        let mut s = Store::in_memory();
        s.add_history(1, "https://a.example/1", "");
        s.add_history(2, "https://b.example/1", "");
        s.add_history(3, "https://b.example/2", "");
        s.add_history(4, "https://c.example/1", "");
        s.add_history(5, "about:blank", "");
        assert_eq!(
            s.top_hosts(2),
            vec!["b.example".to_string(), "a.example".to_string()]
        );
    }

    #[test]
    fn clear_history_empties_everything() {
        let dir = temp("clear");
        let mut s = Store::open(&dir);
        s.add_history(1, "https://a.example/", "A");
        s.clear_history();
        assert!(Store::open(&dir).recent_history(5).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
