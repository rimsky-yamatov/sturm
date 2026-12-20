//! Download bookkeeping: where files go, never overwriting, and a list for `sturm://downloads`.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub id: u32,
    pub url: String,
    pub path: PathBuf,
    pub state: State,
    pub ts: u64,
}

#[derive(Debug, Default)]
pub struct Downloads {
    items: Vec<Download>,
    next_id: u32,
}

impl Downloads {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            next_id: 1,
        }
    }

    pub fn start(&mut self, url: &str, path: PathBuf, ts: u64) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(Download {
            id,
            url: url.to_string(),
            path,
            state: State::Running,
            ts,
        });
        id
    }

    /// Mark the oldest running download of `url` as finished (downloads of one URL finish in order).
    pub fn finish(&mut self, url: &str, path: Option<PathBuf>, ok: bool) {
        if let Some(d) = self
            .items
            .iter_mut()
            .find(|d| d.url == url && d.state == State::Running)
        {
            d.state = if ok { State::Done } else { State::Failed };
            if let Some(p) = path {
                d.path = p;
            }
        }
    }

    pub fn get(&self, id: u32) -> Option<&Download> {
        self.items.iter().find(|d| d.id == id)
    }

    /// Remove finished and failed downloads from the list (the files stay on disk).
    pub fn clear_finished(&mut self) {
        self.items.retain(|d| d.state == State::Running);
    }

    pub fn active_count(&self) -> usize {
        self.items
            .iter()
            .filter(|d| d.state == State::Running)
            .count()
    }

    /// Newest first.
    pub fn newest_first(&self) -> Vec<&Download> {
        self.items.iter().rev().collect()
    }
}

/// The user's download folder (`XDG_DOWNLOAD_DIR`, else `~/Downloads`).
pub fn download_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("XDG_DOWNLOAD_DIR").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    match home {
        Some(h) => PathBuf::from(h).join("Downloads"),
        None => std::env::temp_dir(),
    }
}

/// Keep only the file-name part and drop characters Windows does not allow.
pub fn sanitize_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "download".to_string()
    } else {
        cleaned
    }
}

/// `dir/name`, or `dir/name (1).ext`, `dir/name (2).ext`... so nothing is overwritten.
pub fn unique_path(dir: &Path, name: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let name = sanitize_name(name);
    let first = dir.join(&name);
    if !exists(&first) {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name.as_str(), ""),
    };
    (1u32..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !exists(p))
        .expect("an unused name exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize_name("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_name("a:b*c?.txt"), "a_b_c_.txt");
        assert_eq!(sanitize_name("C:\\x\\y.zip"), "y.zip");
        assert_eq!(sanitize_name("  .. "), "download");
        assert_eq!(sanitize_name(""), "download");
    }

    #[test]
    fn unique_paths_do_not_overwrite() {
        let taken = [
            PathBuf::from("/d/a.txt"),
            PathBuf::from("/d/a (1).txt"),
            PathBuf::from("/d/noext"),
        ];
        let exists = |p: &Path| taken.iter().any(|t| t == p);
        assert_eq!(
            unique_path(Path::new("/d"), "b.txt", exists),
            PathBuf::from("/d/b.txt")
        );
        assert_eq!(
            unique_path(Path::new("/d"), "a.txt", exists),
            PathBuf::from("/d/a (2).txt")
        );
        assert_eq!(
            unique_path(Path::new("/d"), "noext", exists),
            PathBuf::from("/d/noext (1)")
        );
        assert_eq!(
            unique_path(Path::new("/d"), ".hidden", |p| p == Path::new("/d/hidden")),
            PathBuf::from("/d/hidden (1)")
        );
    }

    #[test]
    fn clear_keeps_running_downloads() {
        let mut d = Downloads::new();
        let a = d.start("https://x.example/a", PathBuf::from("/d/a"), 1);
        let b = d.start("https://x.example/b", PathBuf::from("/d/b"), 2);
        d.finish("https://x.example/a", None, true);
        assert!(d.get(a).is_some());
        d.clear_finished();
        assert!(d.get(a).is_none());
        assert!(d.get(b).is_some());
        assert_eq!(d.active_count(), 1);
    }

    #[test]
    fn lifecycle() {
        let mut d = Downloads::new();
        let a = d.start("https://x.example/a", PathBuf::from("/d/a"), 1);
        let b = d.start("https://x.example/b", PathBuf::from("/d/b"), 2);
        assert_eq!((a, b, d.active_count()), (1, 2, 2));
        d.finish("https://x.example/a", Some(PathBuf::from("/d/a2")), true);
        d.finish("https://x.example/b", None, false);
        d.finish("https://x.example/zzz", None, true);
        assert_eq!(d.active_count(), 0);
        let list = d.newest_first();
        assert_eq!(list[0].state, State::Failed);
        assert_eq!(list[1].state, State::Done);
        assert_eq!(list[1].path, PathBuf::from("/d/a2"));
    }
}
