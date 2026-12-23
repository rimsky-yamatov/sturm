//! Finding a fixed-version WebView2 runtime that was unpacked next to `sturm.exe`
//! (needed on Windows 7, where the normal installer does not work).

use std::fs;
use std::path::{Path, PathBuf};

fn has_runtime(dir: &Path) -> bool {
    dir.join("msedgewebview2.exe").is_file()
}

/// Look for `msedgewebview2.exe` in `<base>/webview2`, directly in `<base>`, or one folder below
/// either of them (the fixed-version package unpacks into a `Microsoft.WebView2.FixedVersionRuntime.*`
/// folder). Returns the folder that contains it.
pub fn find_fixed_runtime(base: &Path) -> Option<PathBuf> {
    for dir in [base.join("webview2"), base.to_path_buf()] {
        if has_runtime(&dir) {
            return Some(dir);
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut subs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        // Prefer the highest version when several are present.
        subs.sort();
        subs.reverse();
        if let Some(found) = subs.into_iter().find(|s| has_runtime(s)) {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("sturm-test-wv2-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    fn touch(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("msedgewebview2.exe"), b"").unwrap();
    }

    #[test]
    fn finds_runtime_in_the_webview2_folder() {
        let base = temp("direct");
        touch(&base.join("webview2"));
        assert_eq!(find_fixed_runtime(&base), Some(base.join("webview2")));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn finds_runtime_one_folder_below() {
        let base = temp("nested");
        let inner = base
            .join("webview2")
            .join("Microsoft.WebView2.FixedVersionRuntime.109.0.1518.78.x64");
        touch(&inner);
        assert_eq!(find_fixed_runtime(&base), Some(inner));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn finds_runtime_unpacked_beside_the_exe() {
        let base = temp("beside");
        let inner = base.join("Microsoft.WebView2.FixedVersionRuntime.109.0.1518.78.x64");
        touch(&inner);
        assert_eq!(find_fixed_runtime(&base), Some(inner));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn prefers_the_highest_version() {
        let base = temp("versions");
        touch(
            &base
                .join("webview2")
                .join("Microsoft.WebView2.FixedVersionRuntime.108.0.1.x64"),
        );
        let newer = base
            .join("webview2")
            .join("Microsoft.WebView2.FixedVersionRuntime.109.0.1.x64");
        touch(&newer);
        assert_eq!(find_fixed_runtime(&base), Some(newer));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn returns_none_when_absent() {
        let base = temp("none");
        fs::create_dir_all(base.join("webview2").join("empty")).unwrap();
        assert_eq!(find_fixed_runtime(&base), None);
        assert_eq!(find_fixed_runtime(&base.join("missing")), None);
        let _ = fs::remove_dir_all(&base);
    }
}
