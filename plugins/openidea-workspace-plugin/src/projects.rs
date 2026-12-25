//! Pure workspace project-discovery and merging logic (host-independent and unit-testable).

use crate::root::{basename, join_path, normalize_path, path_key, paths_equal};
use openidea_plugin::FileKind;
use std::collections::BTreeSet;

/// Default comma-separated marker filenames/directories that identify a project.
pub const DEFAULT_PROJECT_MARKERS: &str =
    ".git,package.json,Cargo.toml,pom.xml,build.gradle,build.gradle.kts,go.mod,pyproject.toml";

/// Directory names always skipped when scanning the workspace root.
const IGNORED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "__pycache__",
    "venv",
];

/// A directory entry returned by [`DirReader::read_dir`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirItem {
    pub name: String,
    pub kind: FileKind,
}

/// Errors returned while scanning the workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirError {
    /// `fs.read` capability was not granted or does not cover the workspace root.
    Denied(String),
    /// Any other filesystem error.
    Other(String),
}

/// Filesystem abstraction for discovering sibling projects inside a workspace root.
pub trait DirReader {
    fn read_dir(&self, path: &str) -> Result<Vec<DirItem>, DirError>;
    /// Returns `true` if `path` exists (as a file, directory, or symlink).
    fn exists(&self, path: &str) -> bool;
}

/// A project managed inside the workspace (auto-discovered, manually added, or natively mounted).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectEntry {
    pub name: String,
    pub path: String,
    pub is_git: bool,
    pub is_current: bool,
    pub is_added: bool,
    /// Currently visible as an expandable root in OpenIDEA's native Project (项目) tool window.
    pub is_mounted: bool,
    pub markers: Vec<String>,
}

impl ProjectEntry {
    /// Chooses a native OpenIDEA icon name matching the project's detected technology.
    pub fn icon_name(&self) -> &'static str {
        for m in &self.markers {
            match m.as_str() {
                "Cargo.toml" => return "project-rust",
                "go.mod" => return "project-go",
                "package.json" => return "project-node",
                "pyproject.toml" => return "project-python",
                "pom.xml" | "build.gradle" | "build.gradle.kts" => return "project-java",
                _ => {}
            }
        }
        "folder"
    }
}

/// Parses a comma-separated marker list into clean non-empty marker names.
pub fn parse_markers(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Scans `workspace_root`'s direct children and returns detected projects.
///
/// A direct child directory (or symlinked directory) is included if it is not hidden,
/// not in [`IGNORED_DIRS`], and either contains at least one configured marker or matches
/// `current_project`.
pub fn discover_projects(
    workspace_root: &str,
    current_project: Option<&str>,
    project_markers: &[String],
    include_symlinks: bool,
    fs: &impl DirReader,
) -> Result<Vec<ProjectEntry>, DirError> {
    let root = normalize_path(workspace_root);
    let current = current_project.map(normalize_path);
    let entries = fs.read_dir(root)?;

    let mut projects = Vec::new();
    for item in entries {
        let allowed_kind = match item.kind {
            FileKind::Directory => true,
            FileKind::Symlink => include_symlinks,
            _ => false,
        };
        if !allowed_kind {
            continue;
        }
        if item.name.starts_with('.') || IGNORED_DIRS.contains(&item.name.as_str()) {
            continue;
        }

        let path = join_path(root, &item.name);
        let is_current = current.is_some_and(|c| paths_equal(&path, c));

        let (matched, is_git) = probe_markers(&path, project_markers, fs);
        if !matched.is_empty() || is_current {
            projects.push(ProjectEntry {
                name: item.name,
                path,
                is_git,
                is_current,
                is_added: false,
                is_mounted: is_current,
                markers: matched,
            });
        }
    }

    sort_projects(&mut projects);
    Ok(projects)
}

/// Merges auto-discovered projects, natively mounted workspace members, and manually added
/// paths, filtering out hidden paths.
///
/// When `current_is_container` is `true`, `current_project` is the workspace container itself
/// (not a member project) and is not added as a child project entry.
pub fn merge_projects(
    discovered: Vec<ProjectEntry>,
    native_members: &[String],
    added_paths: &[String],
    hidden_paths: &[String],
    current_project: Option<&str>,
    current_is_container: bool,
    project_markers: &[String],
    fs: &impl DirReader,
) -> Vec<ProjectEntry> {
    let current = if current_is_container {
        None
    } else {
        current_project.map(normalize_path)
    };
    let hidden: BTreeSet<String> = hidden_paths.iter().map(|p| path_key(p)).collect();
    let added_set: BTreeSet<String> = added_paths.iter().map(|p| path_key(p)).collect();
    let mut mounted_set: BTreeSet<String> = native_members.iter().map(|p| path_key(p)).collect();
    if let Some(cur) = current {
        mounted_set.insert(path_key(cur));
    }

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::new();

    for mut p in discovered {
        let key = path_key(&p.path);
        let is_mounted = mounted_set.contains(&key);
        if hidden.contains(&key) && !added_set.contains(&key) && !is_mounted {
            continue;
        }
        p.is_added = added_set.contains(&key);
        p.is_mounted = is_mounted;
        p.is_current = current.is_some_and(|c| paths_equal(c, &p.path));
        seen.insert(key);
        out.push(p);
    }

    for raw in native_members {
        let norm = normalize_path(raw).to_owned();
        let key = path_key(&norm);
        if seen.contains(&key) {
            continue;
        }
        let (matched, is_git) = probe_markers(&norm, project_markers, fs);
        out.push(ProjectEntry {
            name: basename(&norm).to_owned(),
            path: norm.clone(),
            is_git,
            is_current: current.is_some_and(|c| paths_equal(c, &norm)),
            is_added: added_set.contains(&key),
            is_mounted: true,
            markers: matched,
        });
        seen.insert(key);
    }

    for raw in added_paths {
        let norm = normalize_path(raw).to_owned();
        let key = path_key(&norm);
        if seen.contains(&key) {
            continue;
        }
        let (matched, is_git) = probe_markers(&norm, project_markers, fs);
        let is_mounted = mounted_set.contains(&key);
        out.push(ProjectEntry {
            name: basename(&norm).to_owned(),
            path: norm.clone(),
            is_git,
            is_current: current.is_some_and(|c| paths_equal(c, &norm)),
            is_added: true,
            is_mounted,
            markers: matched,
        });
        seen.insert(key);
    }

    if let Some(cur) = current
        && !seen.contains(&path_key(cur))
        && !hidden.contains(&path_key(cur))
    {
        let (matched, is_git) = probe_markers(cur, project_markers, fs);
        out.push(ProjectEntry {
            name: basename(cur).to_owned(),
            path: cur.to_owned(),
            is_git,
            is_current: true,
            is_added: false,
            is_mounted: true,
            markers: matched,
        });
    }

    sort_projects(&mut out);
    out
}

fn probe_markers(
    path: &str,
    project_markers: &[String],
    fs: &impl DirReader,
) -> (Vec<String>, bool) {
    let mut matched = Vec::new();
    let mut is_git = false;
    for marker in project_markers {
        if fs.exists(&join_path(path, marker)) {
            if marker == ".git" {
                is_git = true;
            }
            matched.push(marker.clone());
        }
    }
    if !is_git && fs.exists(&join_path(path, ".git")) {
        is_git = true;
    }
    (matched, is_git)
}

fn sort_projects(projects: &mut [ProjectEntry]) {
    projects.sort_by(|a, b| {
        b.is_current
            .cmp(&a.is_current)
            .then_with(|| b.is_mounted.cmp(&a.is_mounted))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
            .then_with(|| a.name.cmp(&b.name))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeDir {
        entries: Vec<DirItem>,
        existing: BTreeSet<String>,
    }

    impl DirReader for FakeDir {
        fn read_dir(&self, _path: &str) -> Result<Vec<DirItem>, DirError> {
            Ok(self.entries.clone())
        }

        fn exists(&self, path: &str) -> bool {
            self.existing.contains(path)
        }
    }

    #[test]
    fn filters_ignores_and_sorts_current_first() {
        let fs = FakeDir {
            entries: vec![
                DirItem {
                    name: ".git".into(),
                    kind: FileKind::Directory,
                },
                DirItem {
                    name: ".openidea-workspace".into(),
                    kind: FileKind::File,
                },
                DirItem {
                    name: "node_modules".into(),
                    kind: FileKind::Directory,
                },
                DirItem {
                    name: "target".into(),
                    kind: FileKind::Directory,
                },
                DirItem {
                    name: "notes".into(),
                    kind: FileKind::Directory,
                },
                DirItem {
                    name: "web-app".into(),
                    kind: FileKind::Directory,
                },
                DirItem {
                    name: "api-server".into(),
                    kind: FileKind::Directory,
                },
                DirItem {
                    name: "workspace-plugin".into(),
                    kind: FileKind::Directory,
                },
                DirItem {
                    name: "README.md".into(),
                    kind: FileKind::File,
                },
            ],
            existing: [
                "/ws/node_modules/package.json",
                "/ws/web-app/.git",
                "/ws/web-app/package.json",
                "/ws/api-server/go.mod",
                "/ws/api-server/.git",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        };

        let markers = parse_markers(DEFAULT_PROJECT_MARKERS);
        let found =
            discover_projects("/ws", Some("/ws/workspace-plugin"), &markers, true, &fs).unwrap();
        let names: Vec<&str> = found.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["workspace-plugin", "api-server", "web-app"]);

        assert!(found[0].is_current);
        assert!(found[0].is_mounted);
        assert!(!found[0].is_git);
        assert_eq!(found[0].icon_name(), "folder");
        assert!(found[1].is_git);
        assert_eq!(found[1].icon_name(), "project-go");
        assert!(found[2].is_git);
        assert_eq!(found[2].icon_name(), "project-node");
    }

    #[test]
    fn merges_native_members_and_sorts_mounted_before_unmounted() {
        let fs = FakeDir {
            entries: vec![],
            existing: ["/other/extra/.git", "/other/extra/Cargo.toml"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        let discovered = vec![
            ProjectEntry {
                name: "aaa-unmounted".into(),
                path: "/ws/aaa-unmounted".into(),
                is_git: true,
                is_current: false,
                is_added: false,
                is_mounted: false,
                markers: vec![".git".into()],
            },
            ProjectEntry {
                name: "zzz-mounted".into(),
                path: "/ws/zzz-mounted".into(),
                is_git: true,
                is_current: false,
                is_added: false,
                is_mounted: false,
                markers: vec![".git".into()],
            },
            ProjectEntry {
                name: "hidden-proj".into(),
                path: "/ws/hidden-proj".into(),
                is_git: true,
                is_current: false,
                is_added: false,
                is_mounted: false,
                markers: vec![".git".into()],
            },
        ];
        let markers = parse_markers(DEFAULT_PROJECT_MARKERS);
        let merged = merge_projects(
            discovered,
            &["/ws/cur".into(), "/ws/zzz-mounted".into()],
            &["/other/extra".into()],
            &["/ws/hidden-proj".into()],
            Some("/ws/cur"),
            false,
            &markers,
            &fs,
        );
        let names: Vec<&str> = merged.iter().map(|p| p.name.as_str()).collect();
        // cur (current+mounted), zzz-mounted (mounted), aaa-unmounted, extra
        assert_eq!(names, vec!["cur", "zzz-mounted", "aaa-unmounted", "extra"]);
        assert!(merged[0].is_current && merged[0].is_mounted);
        assert!(!merged[1].is_current && merged[1].is_mounted);
        assert!(!merged[2].is_mounted);
        assert!(merged[3].is_added && !merged[3].is_mounted);
        assert_eq!(merged[3].icon_name(), "project-rust");
    }

    #[test]
    fn container_workspace_does_not_include_container_root_as_child() {
        let fs = FakeDir {
            entries: vec![],
            existing: BTreeSet::new(),
        };
        let markers = parse_markers(DEFAULT_PROJECT_MARKERS);
        let merged = merge_projects(
            vec![],
            &["/ws/app-a".into(), "/ws/app-b".into()],
            &[],
            &[],
            Some("/ws"),
            true,
            &markers,
            &fs,
        );
        let names: Vec<&str> = merged.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["app-a", "app-b"]);
        assert!(merged.iter().all(|p| p.is_mounted && !p.is_current));
    }

    #[test]
    fn propagates_denied_error() {
        struct DeniedDir;
        impl DirReader for DeniedDir {
            fn read_dir(&self, _path: &str) -> Result<Vec<DirItem>, DirError> {
                Err(DirError::Denied("fs.read:~/".into()))
            }
            fn exists(&self, _path: &str) -> bool {
                false
            }
        }
        let markers = parse_markers(DEFAULT_PROJECT_MARKERS);
        let err = discover_projects("/ws", None, &markers, true, &DeniedDir).unwrap_err();
        assert!(matches!(err, DirError::Denied(_)));
    }

    #[test]
    fn skips_projected_symlinks_in_container_workspace_root() {
        let fs = FakeDir {
            entries: vec![
                DirItem {
                    name: "pi-harness".into(),
                    kind: FileKind::Symlink,
                },
                DirItem {
                    name: "youwei-trading-agent".into(),
                    kind: FileKind::Symlink,
                },
            ],
            existing: [
                "/ws/taurusdb/pi-harness/.git",
                "/ws/taurusdb/youwei-trading-agent/.git",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        };
        let markers = parse_markers(DEFAULT_PROJECT_MARKERS);
        let discovered = discover_projects("/ws/taurusdb", None, &markers, false, &fs).unwrap();
        assert!(discovered.is_empty());

        let merged = merge_projects(
            discovered,
            &[
                "/projects/pi-harness".into(),
                "/projects/youwei-trading-agent".into(),
            ],
            &[],
            &[],
            Some("/ws/taurusdb"),
            true,
            &markers,
            &fs,
        );
        let names: Vec<&str> = merged.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["pi-harness", "youwei-trading-agent"]);
    }
}
