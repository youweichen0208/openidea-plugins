//! Pure workspace-root resolution logic (host-independent and unit-testable).

/// Abstraction over filesystem existence probing so root resolution can be tested
/// without touching the real host.
pub trait Probe {
    /// Returns:
    /// - `Some(true)` if `path` exists as a regular file,
    /// - `Some(false)` if `path` does not exist or is not a regular file,
    /// - `None` if probing `path` is denied (e.g., `fs.read` not granted or walked outside grant).
    fn is_file(&self, path: &str) -> Option<bool>;
}

/// How the workspace root was determined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Active window is itself an OpenIDEA native Container Workspace (`.openidea/workspace.json`).
    NativeContainer,
    /// Explicitly pinned via "Set Workspace Root…".
    Custom,
    /// Found the configured marker file in this directory.
    Marker,
    /// Fell back to the open project's direct parent directory.
    ParentFallback,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::NativeContainer => "OpenIDEA workspace",
            Self::Custom => "custom root",
            Self::Marker => "marker file",
            Self::ParentFallback => "parent directory (fallback)",
        }
    }
}

/// The resolved workspace root and how it was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub root: String,
    pub source: Source,
}

/// Walks upward from `project_root` (starting with `project_root` itself, up to `max_up`
/// ancestor levels) looking for `marker`. Stops before leaving `home` (if provided) or as
/// soon as `fs.is_file` returns `None` (permission denied).
///
/// Falls back to `project_root`'s direct parent directory (or `project_root` itself if it
/// has no parent).
pub fn resolve_root(
    project_root: &str,
    home: Option<&str>,
    marker: &str,
    max_up: usize,
    fs: &impl Probe,
) -> Resolved {
    let normalized = normalize_path(project_root);
    let marker = marker.trim();

    if !marker.is_empty() {
        for dir in ancestors(normalized).take(max_up.saturating_add(1)) {
            if let Some(h) = home
                && !is_within(dir, h)
            {
                break;
            }
            match fs.is_file(&join_path(dir, marker)) {
                Some(true) => {
                    return Resolved {
                        root: dir.to_owned(),
                        source: Source::Marker,
                    };
                }
                Some(false) => {}
                None => break,
            }
        }
    }

    let fallback = parent_dir(normalized).unwrap_or(normalized);
    Resolved {
        root: fallback.to_owned(),
        source: Source::ParentFallback,
    }
}

/// Strips redundant trailing path separators while preserving filesystem roots (`/` or `C:\`).
pub fn normalize_path(path: &str) -> &str {
    let mut s = path;
    while s.len() > 1 && (s.ends_with('/') || s.ends_with('\\')) {
        if is_windows_drive_root(s) {
            break;
        }
        s = &s[..s.len() - 1];
    }
    s
}

/// Returns the direct parent directory of `path`, or `None` if `path` is a filesystem root.
pub fn parent_dir(path: &str) -> Option<&str> {
    let s = normalize_path(path);
    if s.is_empty() || s == "/" || s == "\\" || is_windows_drive_root(s) {
        return None;
    }
    let idx = s.rfind(['/', '\\'])?;
    if idx == 0 {
        return Some(&s[..1]);
    }
    if idx == 2 && s.as_bytes().get(1) == Some(&b':') && s.as_bytes()[0].is_ascii_alphabetic() {
        return Some(&s[..=2]);
    }
    Some(&s[..idx])
}

/// Iterates `path` followed by its parent directories up to the filesystem root.
pub fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    let start = normalize_path(path);
    std::iter::successors(Some(start), |cur| parent_dir(cur))
}

/// Joins a directory path and a single child segment using the directory's separator style.
pub fn join_path(dir: &str, child: &str) -> String {
    let child = child.trim_start_matches(['/', '\\']);
    if dir.is_empty() {
        return child.to_owned();
    }
    if dir.ends_with('/') || dir.ends_with('\\') {
        format!("{dir}{child}")
    } else {
        let sep = if dir.contains('\\') && !dir.contains('/') { '\\' } else { '/' };
        format!("{dir}{sep}{child}")
    }
}

/// Returns whether `path` is equal to `base` or strictly inside `base`.
pub fn is_within(path: &str, base: &str) -> bool {
    let path = normalize_path(path);
    let base = normalize_path(base);
    if path == base {
        return true;
    }
    if base == "/" || base == "\\" || is_windows_drive_root(base) {
        return path.starts_with(base);
    }
    match path.strip_prefix(base) {
        Some(rest) => rest.starts_with('/') || rest.starts_with('\\'),
        None => false,
    }
}

/// Returns the final path segment (directory or file name).
pub fn basename(path: &str) -> &str {
    let s = normalize_path(path);
    s.rsplit(['/', '\\']).find(|seg| !seg.is_empty()).unwrap_or(s)
}

fn is_windows_drive_root(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    struct FakeFs {
        files: BTreeSet<String>,
        allowed_root: Option<String>,
    }

    impl FakeFs {
        fn new(files: &[&str], allowed_root: Option<&str>) -> Self {
            Self {
                files: files.iter().map(|s| (*s).to_owned()).collect(),
                allowed_root: allowed_root.map(str::to_owned),
            }
        }
    }

    impl Probe for FakeFs {
        fn is_file(&self, path: &str) -> Option<bool> {
            if let Some(root) = &self.allowed_root {
                if !is_within(path, root) {
                    return None;
                }
            }
            Some(self.files.contains(path))
        }
    }

    #[test]
    fn finds_marker_in_project_root() {
        let fs = FakeFs::new(&["/Users/alice/ws/app/.openidea-workspace"], Some("/Users/alice"));
        let res = resolve_root("/Users/alice/ws/app", Some("/Users/alice"), ".openidea-workspace", 5, &fs);
        assert_eq!(res.root, "/Users/alice/ws/app");
        assert_eq!(res.source, Source::Marker);
    }

    #[test]
    fn finds_marker_one_level_up() {
        let fs = FakeFs::new(&["/Users/alice/projects/.openidea-workspace"], Some("/Users/alice"));
        let res = resolve_root("/Users/alice/projects/api/", Some("/Users/alice"), ".openidea-workspace", 5, &fs);
        assert_eq!(res.root, "/Users/alice/projects");
        assert_eq!(res.source, Source::Marker);
    }

    #[test]
    fn finds_marker_three_levels_up() {
        let fs = FakeFs::new(&["/Users/alice/org/.openidea-workspace"], Some("/Users/alice"));
        let res = resolve_root(
            "/Users/alice/org/team/services/billing",
            Some("/Users/alice"),
            ".openidea-workspace",
            5,
            &fs,
        );
        assert_eq!(res.root, "/Users/alice/org");
        assert_eq!(res.source, Source::Marker);
    }

    #[test]
    fn respects_max_levels_up() {
        let fs = FakeFs::new(&["/Users/alice/org/.openidea-workspace"], Some("/Users/alice"));
        let res = resolve_root(
            "/Users/alice/org/team/services/billing",
            Some("/Users/alice"),
            ".openidea-workspace",
            2,
            &fs,
        );
        assert_eq!(res.root, "/Users/alice/org/team/services");
        assert_eq!(res.source, Source::ParentFallback);
    }

    #[test]
    fn stops_at_home_directory() {
        let fs = FakeFs::new(&["/Users/.openidea-workspace"], None);
        let res = resolve_root("/Users/alice/projects/app", Some("/Users/alice"), ".openidea-workspace", 10, &fs);
        assert_eq!(res.root, "/Users/alice/projects");
        assert_eq!(res.source, Source::ParentFallback);
    }

    #[test]
    fn falls_back_when_marker_missing() {
        let fs = FakeFs::new(&[], Some("/Users/alice"));
        let res = resolve_root("/Users/alice/projects/app", Some("/Users/alice"), ".openidea-workspace", 5, &fs);
        assert_eq!(res.root, "/Users/alice/projects");
        assert_eq!(res.source, Source::ParentFallback);
    }

    #[test]
    fn falls_back_cleanly_when_fs_read_denied() {
        struct DeniedFs;
        impl Probe for DeniedFs {
            fn is_file(&self, _path: &str) -> Option<bool> {
                None
            }
        }
        let res = resolve_root("/Users/alice/projects/app", Some("/Users/alice"), ".openidea-workspace", 5, &DeniedFs);
        assert_eq!(res.root, "/Users/alice/projects");
        assert_eq!(res.source, Source::ParentFallback);
    }

    #[test]
    fn stops_at_sandbox_boundary_without_explicit_home() {
        let fs = FakeFs::new(&["/Users/.openidea-workspace"], Some("/Users/alice"));
        let res = resolve_root("/Users/alice/projects/app", None, ".openidea-workspace", 10, &fs);
        assert_eq!(res.root, "/Users/alice/projects");
        assert_eq!(res.source, Source::ParentFallback);
    }

    #[test]
    fn handles_sibling_prefix_in_is_within() {
        assert!(!is_within("/Users/alice2/projects", "/Users/alice"));
        assert!(is_within("/Users/alice/projects", "/Users/alice"));
        assert!(is_within("/Users/alice", "/Users/alice"));
    }

    #[test]
    fn handles_windows_paths() {
        let fs = FakeFs::new(&[r"C:\Users\alice\ws\.openidea-workspace"], Some(r"C:\Users\alice"));
        let res = resolve_root(
            r"C:\Users\alice\ws\app",
            Some(r"C:\Users\alice"),
            ".openidea-workspace",
            5,
            &fs,
        );
        assert_eq!(res.root, r"C:\Users\alice\ws");
        assert_eq!(res.source, Source::Marker);
    }
}
