//! Persistent workspace customizations stored in `host::storage`:
//! - custom workspace root override per project,
//! - manually added project folders per workspace root,
//! - hidden (removed) auto-discovered project folders per workspace root.

use crate::root::{normalize_path, path_key, paths_equal};
use openidea_plugin::host;

const CUSTOM_ROOT_PREFIX: &str = "workspace.custom_root:";
const ADDED_PREFIX: &str = "workspace.added:";
const HIDDEN_PREFIX: &str = "workspace.hidden:";

fn encode_list(items: &[String]) -> String {
    items.join("\n")
}

fn decode_list(raw: &str) -> Vec<String> {
    raw.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| normalize_path(s).to_owned())
        .collect()
}

pub fn get_custom_root(project_root: &str) -> Option<String> {
    let key = format!("{CUSTOM_ROOT_PREFIX}{}", path_key(project_root));
    host::storage::get(&key)
        .ok()
        .flatten()
        .map(|s| normalize_path(s.trim()).to_owned())
        .filter(|s| !s.is_empty())
}

pub fn set_custom_root(project_root: &str, workspace_root: &str) {
    let key = format!("{CUSTOM_ROOT_PREFIX}{}", path_key(project_root));
    let _ = host::storage::set(&key, normalize_path(workspace_root));
}

pub fn clear_custom_root(project_root: &str) {
    let key = format!("{CUSTOM_ROOT_PREFIX}{}", path_key(project_root));
    let _ = host::storage::delete(&key);
}

pub fn get_added_projects(workspace_root: &str) -> Vec<String> {
    let key = format!("{ADDED_PREFIX}{}", path_key(workspace_root));
    host::storage::get(&key)
        .ok()
        .flatten()
        .map(|raw| decode_list(&raw))
        .unwrap_or_default()
}

pub fn get_hidden_projects(workspace_root: &str) -> Vec<String> {
    let key = format!("{HIDDEN_PREFIX}{}", path_key(workspace_root));
    host::storage::get(&key)
        .ok()
        .flatten()
        .map(|raw| decode_list(&raw))
        .unwrap_or_default()
}

/// Adds `project_path` to the workspace's added list (and unhides it if it was hidden).
/// Returns `true` if the list changed.
pub fn add_project(workspace_root: &str, project_path: &str) -> bool {
    let ws_key = path_key(workspace_root);
    let target = normalize_path(project_path).to_owned();

    let mut changed = false;

    // Unhide if previously hidden.
    let mut hidden = get_hidden_projects(workspace_root);
    let before = hidden.len();
    hidden.retain(|p| !paths_equal(p, &target));
    if hidden.len() != before {
        let key = format!("{HIDDEN_PREFIX}{ws_key}");
        if hidden.is_empty() {
            let _ = host::storage::delete(&key);
        } else {
            let _ = host::storage::set(&key, &encode_list(&hidden));
        }
        changed = true;
    }

    let mut added = get_added_projects(workspace_root);
    if !added.iter().any(|p| paths_equal(p, &target)) {
        added.push(target);
        let key = format!("{ADDED_PREFIX}{ws_key}");
        let _ = host::storage::set(&key, &encode_list(&added));
        changed = true;
    }

    changed
}

/// Removes `project_path` from the manually added list without hiding it.
pub fn remove_added_project(workspace_root: &str, project_path: &str) -> bool {
    let ws_key = path_key(workspace_root);
    let mut added = get_added_projects(workspace_root);
    let before = added.len();
    added.retain(|p| !paths_equal(p, project_path));
    if added.len() != before {
        let key = format!("{ADDED_PREFIX}{ws_key}");
        if added.is_empty() {
            let _ = host::storage::delete(&key);
        } else {
            let _ = host::storage::set(&key, &encode_list(&added));
        }
        return true;
    }
    false
}

/// Removes a manually added project, or hides an auto-discovered project.
/// Returns `true` if removed from `added`, `false` if hidden from auto-discovery.
pub fn remove_or_hide_project(workspace_root: &str, project_path: &str, was_added: bool) -> bool {
    let ws_key = path_key(workspace_root);
    let target = normalize_path(project_path).to_owned();

    if remove_added_project(workspace_root, &target) && was_added {
        return true;
    }

    let mut hidden = get_hidden_projects(workspace_root);
    if !hidden.iter().any(|p| paths_equal(p, &target)) {
        hidden.push(target);
        let key = format!("{HIDDEN_PREFIX}{ws_key}");
        let _ = host::storage::set(&key, &encode_list(&hidden));
    }
    false
}

/// Clears hidden projects for `workspace_root` and any custom root for `project_root`.
pub fn reset_workspace(project_root: &str, workspace_root: &str) {
    clear_custom_root(project_root);
    let key = format!("{HIDDEN_PREFIX}{}", path_key(workspace_root));
    let _ = host::storage::delete(&key);
}
