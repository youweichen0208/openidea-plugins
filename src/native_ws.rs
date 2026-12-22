//! Parser and helpers for OpenIDEA's native `.openidea/workspace.json` format.
//!
//! OpenIDEA supports two native multi-project modes using the same file:
//! - **Container Workspace**: `projects[0] != project_root` (e.g. `~/projects/.openidea/workspace.json`
//!   listing child projects). Opening this folder shows every project expandable inside the native
//!   Project panel and starts built-in terminals in `project_root`.
//! - **Attached Projects**: `projects[0] == project_root` (e.g. `~/projects/app-a/.openidea/workspace.json`
//!   listing `app-a` plus attached sibling folders). Attached projects appear inside the native
//!   Project panel without changing windows.

use crate::root::{join_path, normalize_path};
use serde::Deserialize;

pub const WORKSPACE_FILE: &str = ".openidea/workspace.json";

#[derive(Debug, Deserialize)]
struct WorkspaceFile {
    version: u32,
    name: String,
    #[serde(default)]
    projects: Vec<String>,
}

/// Native multi-project state of the active OpenIDEA window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeMode {
    /// Current window is a native Container Workspace (`projects[0] != project_root`).
    Container { name: String, members: Vec<String> },
    /// Current window is a primary project with attached sibling projects (`projects[0] == project_root`).
    Attached { name: String, members: Vec<String> },
    /// Plain single-project window (no `.openidea/workspace.json`).
    Single,
}

impl NativeMode {
    /// All member project paths listed in `.openidea/workspace.json` (empty for [`Self::Single`]).
    pub fn members(&self) -> &[String] {
        match self {
            Self::Container { members, .. } | Self::Attached { members, .. } => members,
            Self::Single => &[],
        }
    }

    pub fn is_container(&self) -> bool {
        matches!(self, Self::Container { .. })
    }

    /// Returns `true` if `path` is currently mounted as a top-level root in OpenIDEA's Project panel.
    pub fn is_mounted(&self, path: &str, project_root: &str) -> bool {
        let target = normalize_path(path);
        match self {
            Self::Container { members, .. } => members.iter().any(|m| normalize_path(m) == target),
            Self::Attached { members, .. } => {
                normalize_path(project_root) == target || members.iter().any(|m| normalize_path(m) == target)
            }
            Self::Single => normalize_path(project_root) == target,
        }
    }

    /// The native OpenIDEA action id used to remove/detach a member from the Project panel.
    pub fn detach_action(&self) -> &'static str {
        match self {
            Self::Container { .. } => "workspace.removeProject",
            Self::Attached { .. } | Self::Single => "project.detach",
        }
    }
}

/// Parses `.openidea/workspace.json` relative to `project_root`.
/// Returns `None` if the JSON is invalid or an unsupported version.
pub fn parse_workspace_json(project_root: &str, raw: &str) -> Option<NativeMode> {
    let parsed: WorkspaceFile = serde_json::from_str(raw).ok()?;
    if parsed.version != 1 {
        return None;
    }
    let root = normalize_path(project_root);
    let mut members = Vec::with_capacity(parsed.projects.len());
    for entry in parsed.projects {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let abs = if is_absolute(trimmed) {
            normalize_path(trimmed).to_owned()
        } else {
            normalize_path(&join_path(root, trimmed)).to_owned()
        };
        if !members.contains(&abs) {
            members.push(abs);
        }
    }

    let is_container = members.first().is_none_or(|first| normalize_path(first) != root);
    let name = parsed.name.trim().to_owned();
    if is_container {
        Some(NativeMode::Container { name, members })
    } else {
        Some(NativeMode::Attached { name, members })
    }
}

fn is_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with('/')
        || path.starts_with('\\')
        || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_container_workspace_and_relative_paths() {
        let raw = r#"{
            "version": 1,
            "name": "projects",
            "projects": [
                "/Users/alice/projects/app-a",
                "app-b/"
            ]
        }"#;
        let mode = parse_workspace_json("/Users/alice/projects", raw).unwrap();
        assert!(mode.is_container());
        assert_eq!(mode.detach_action(), "workspace.removeProject");
        assert_eq!(
            mode.members(),
            &["/Users/alice/projects/app-a", "/Users/alice/projects/app-b"]
        );
        assert!(mode.is_mounted("/Users/alice/projects/app-a", "/Users/alice/projects"));
        assert!(mode.is_mounted("/Users/alice/projects/app-b", "/Users/alice/projects"));
        assert!(!mode.is_mounted("/Users/alice/projects/app-c", "/Users/alice/projects"));
    }

    #[test]
    fn parses_attached_projects_workspace() {
        let raw = r#"{
            "version": 1,
            "name": "app-a",
            "projects": [
                "/Users/alice/projects/app-a",
                "/Users/alice/projects/app-b"
            ]
        }"#;
        let mode = parse_workspace_json("/Users/alice/projects/app-a", raw).unwrap();
        assert!(!mode.is_container());
        assert_eq!(mode.detach_action(), "project.detach");
        assert!(mode.is_mounted("/Users/alice/projects/app-a", "/Users/alice/projects/app-a"));
        assert!(mode.is_mounted("/Users/alice/projects/app-b", "/Users/alice/projects/app-a"));
        assert!(!mode.is_mounted("/Users/alice/projects/app-c", "/Users/alice/projects/app-a"));
    }

    #[test]
    fn rejects_unsupported_version_and_invalid_json() {
        assert_eq!(parse_workspace_json("/ws", r#"{"version":2,"name":"x","projects":[]}"#), None);
        assert_eq!(parse_workspace_json("/ws", "not json"), None);
    }
}
