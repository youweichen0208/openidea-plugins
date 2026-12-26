//! Workspace plugin for OpenIDEA.
//!
//! Manages isolated multi-project workspaces and their project links from a native **Workspace**
//! sidebar, refreshes Git status across member projects, and pulls fast-forward changes.

pub mod agents_scaffold;
pub mod git;
pub mod native_ws;
pub mod projection;
pub mod projects;
pub mod root;
pub mod settings_toml;
pub mod state;
mod workspace_html;

use agents_scaffold::{
    parse_scaffold_counts, scaffold_agents_command, scaffold_agents_powershell_command,
};
use git::{
    PullOutcome, format_pull_report, format_status_table, parse_status, pull_args, status_args,
};
use native_ws::{NativeMode, WORKSPACE_FILE, parse_workspace_json};
use openidea_plugin::views::{Body, Button, View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Context, Error, Event, FileKind, Invocation, NotificationAction, NotificationLevel, PickItem,
    Plugin, Project, StatusItem, host, register_plugin,
};
use projection::{
    DEFAULT_WORKSPACES_BASE, IsolatedMode, ProjectionPlan, assign_link_names,
    create_workspace_command_args, create_workspace_powershell_command,
    delete_workspace_command_args, delete_workspace_powershell_command, fingerprint,
    is_managed_isolated_dir, is_windows_create, is_windows_host, plan_projection, sanitize_slug,
    sync_command_args, sync_powershell_command,
};
use projects::{
    DEFAULT_PROJECT_MARKERS, DirError, DirItem, DirReader, ProjectEntry, discover_projects,
    merge_projects, parse_markers,
};
use root::{
    Probe, Resolved, Source, basename, join_path, normalize_path, path_key, paths_equal,
    resolve_root,
};
use settings_toml::{
    SETTINGS_FILE, read_terminal_start_directory, remove_terminal_start_directory,
    upsert_terminal_start_directory,
};
use std::collections::{BTreeMap, BTreeSet};

const VIEW_ID: &str = "workspace";
const STATUS_ITEM_ID: &str = "workspace-root";
const NATIVE_PROJECT_VIEW_ID: &str = "project";
const OUTPUT_CHANNEL: &str = "Workspace";
const FALLBACK_HINT_KEY: &str = "workspace.fallback_hint_shown";
const DEFAULT_MARKER: &str = ".openidea-workspace";
const DEFAULT_MAX_LEVELS_UP: usize = 5;
const SYNC_TIMER_ID: &str = "workspace-sync";
const TRUST_RETRY_TIMER_ID: &str = "workspace-trust-retry";
const MAX_TRUST_RETRIES: u8 = 12;
const AUTO_COLLAPSE_PROJECT_THRESHOLD: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
enum SyncState {
    Synced(String),
    WaitingForTrust,
    CapabilityDenied(String),
    Failed(String),
}

#[derive(Default)]
pub struct WorkspacePlugin {
    /// Cached single-line Git status summary per normalized project path (updated by Git Status).
    git_summaries: BTreeMap<String, String>,
    /// Host home directory resolved once for UI APIs that cannot accept `~/` paths.
    host_home: Option<String>,
    /// Last synced projection fingerprint per project root so repeated wakeup events are O(1) no-ops.
    synced_fingerprints: BTreeMap<String, String>,
    /// Last link-sync state per project root, surfaced in `Workspace: Show Info` and the sidebar status line.
    sync_states: BTreeMap<String, SyncState>,
    /// Generic Container Workspace roots already switched/prompted to their named directory this session.
    switched_from: BTreeSet<String>,
    /// Tree item keys currently collapsed by the user in the Workspace panel.
    collapsed: BTreeSet<String>,
    /// Workspace roots explicitly expanded by the user when automatic collapsing is active.
    expanded: BTreeSet<String>,
    /// Root of the workspace selected for Workspace Terminal in this plugin session.
    selected_workspace: Option<String>,
    /// Whether the latest render used automatic collapsing for all workspace roots.
    auto_collapsed: bool,
    /// Ensures background sync notifies at most once per session when the platform shell capability is not granted.
    shell_permission_hint_shown: bool,
    /// Bounded retry counter while waiting for a newly opened workspace to be trusted.
    trust_retry_attempts: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkspaceChoice {
    root: String,
    name: String,
    members: Vec<String>,
}

struct Settings {
    marker: String,
    max_levels_up: usize,
    project_markers: Vec<String>,
    auto_attach_added: bool,
    isolated_mode: IsolatedMode,
    isolated_dir: String,
    auto_switch_named_workspace: bool,
    auto_scaffold_agents_md: bool,
    open_in_new_window: bool,
}

impl Settings {
    fn load() -> Self {
        let marker = host::setting_string("marker")
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_MARKER.to_owned());

        let max_levels_up = host::setting_number("maxLevelsUp")
            .map(|n| n.clamp(0.0, 32.0) as usize)
            .unwrap_or(DEFAULT_MAX_LEVELS_UP);

        let raw_markers = host::setting_string("projectMarkers")
            .unwrap_or_else(|| DEFAULT_PROJECT_MARKERS.to_owned());
        let project_markers = parse_markers(&raw_markers);

        let auto_attach_added = host::setting_bool("autoAttachAdded").unwrap_or(true);
        let isolated_mode =
            IsolatedMode::parse(host::setting_string("isolatedTerminalMode").as_deref());
        let isolated_dir = host::setting_string("isolatedWorkspaceDir")
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_WORKSPACES_BASE.to_owned());
        let auto_switch_named_workspace =
            host::setting_bool("autoSwitchNamedWorkspace").unwrap_or(true);
        let auto_scaffold_agents_md = host::setting_bool("autoScaffoldAgentsMd").unwrap_or(true);
        let open_in_new_window = host::setting_bool("openInNewWindow").unwrap_or(false);

        Self {
            marker,
            max_levels_up,
            project_markers,
            auto_attach_added,
            isolated_mode,
            isolated_dir,
            auto_switch_named_workspace,
            auto_scaffold_agents_md,
            open_in_new_window,
        }
    }
}

struct HostFs;

impl Probe for HostFs {
    fn is_file(&self, path: &str) -> Option<bool> {
        match host::fs::stat(path) {
            Ok(stat) => Some(matches!(stat.kind, FileKind::File | FileKind::Symlink)),
            Err(Error::NotFound(_)) => Some(false),
            Err(Error::Denied(_)) => None,
            Err(_) => Some(false),
        }
    }
}

impl DirReader for HostFs {
    fn read_dir(&self, path: &str) -> Result<Vec<DirItem>, DirError> {
        match host::fs::read_dir(path) {
            Ok(entries) => Ok(entries
                .into_iter()
                .map(|e| DirItem {
                    name: e.name,
                    kind: e.kind,
                })
                .collect()),
            Err(Error::Denied(cap)) => Err(DirError::Denied(cap)),
            Err(e) => Err(DirError::Other(e.to_string())),
        }
    }

    fn exists(&self, path: &str) -> bool {
        // Native workspace members may sit outside every `fs.read` grant. Their owning
        // open project can still resolve them through the granted `project.read` capability.
        if let Some(project) = host::project_of(path)
            && let Ok(true) = project.exists(path)
        {
            return true;
        }
        host::fs::stat(path).is_ok()
    }
}

/// Parses a view tree item key (`"root:<path>"`, `"mounted:<path>"`, `"project:<path>"`, `"added:<path>"`).
fn parse_item_key(key: &str) -> Option<(&str, &str)> {
    let (kind, path) = key.split_once(':')?;
    if path.is_empty() {
        return None;
    }
    Some((kind, path))
}

fn workspace_item_key(kind: &str, workspace_root: &str, project_path: &str) -> String {
    format!(
        "{}:{}",
        kind,
        serde_json::json!([workspace_root, project_path])
    )
}

fn parse_managed_item_key(key: &str) -> Option<(String, String)> {
    let payload = key.strip_prefix("managed:")?;
    let parts: Vec<String> = serde_json::from_str(payload).ok()?;
    if parts.len() != 2 || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    Some((parts[0].clone(), parts[1].clone()))
}

fn read_native_mode(project: &Project, project_root: &str) -> NativeMode {
    match project.read_file(WORKSPACE_FILE) {
        Ok(raw) => parse_workspace_json(project_root, &raw).unwrap_or(NativeMode::Single),
        Err(_) => NativeMode::Single,
    }
}

fn has_container_workspace_at(dir: &str) -> bool {
    let file = join_path(dir, WORKSPACE_FILE);
    match host::fs::read_file(&file) {
        Ok(raw) => parse_workspace_json(dir, &raw).is_some_and(|m| m.is_container()),
        Err(_) => false,
    }
}

fn is_workspace_manifest_path(path: &str) -> bool {
    let norm = path.replace('\\', "/");
    norm.eq_ignore_ascii_case(WORKSPACE_FILE)
        || norm
            .to_ascii_lowercase()
            .ends_with("/.openidea/workspace.json")
}

fn should_sync_terminal_setting(native: &NativeMode) -> bool {
    match native {
        NativeMode::Container { .. } => true,
        NativeMode::Attached { members, .. } => members.len() > 1,
        NativeMode::Single => false,
    }
}

fn workspace_root_label<'a>(native: &'a NativeMode, workspace_root: &'a str) -> &'a str {
    match native {
        NativeMode::Container { name, .. } if !name.is_empty() => name.as_str(),
        _ => basename(workspace_root),
    }
}

fn expand_home(path: &str, home: &str) -> String {
    let path = normalize_path(path);
    let relative = if path == "~" {
        Some("")
    } else {
        path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"))
    };
    if let Some(relative) = relative {
        return if relative.is_empty() {
            normalize_path(home).to_owned()
        } else {
            join_path(normalize_path(home), relative)
        };
    }
    path.to_owned()
}

fn absolute_workspace_base(path: &str) -> String {
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        return expand_home(path, &home);
    }
    normalize_path(path).to_owned()
}

fn absolute_workspace_base_with_home(path: &str, home: Option<&str>) -> String {
    match home {
        Some(home) => expand_home(path, home),
        None => absolute_workspace_base(path),
    }
}

/// Matches `~/relative/path` against an absolute path with the same trailing segments.
/// WASI plugins have no environment variables, so this remains necessary until the host-home
/// probe completes and is also a fallback when that probe is unavailable.
fn home_relative_matches_absolute(path: &str, absolute: &str) -> bool {
    let path = normalize_path(path);
    let relative = path
        .strip_prefix("~/")
        .or_else(|| path.strip_prefix("~\\"))
        .filter(|relative| !relative.is_empty());
    let Some(relative) = relative else {
        return false;
    };
    let absolute = normalize_path(absolute);
    if absolute.starts_with('~') {
        return false;
    }
    let windows = root::is_windows_path(absolute);
    let absolute_key = path_key(absolute).replace('\\', "/");
    let relative_key = if windows {
        relative.replace('\\', "/").to_lowercase()
    } else {
        relative.replace('\\', "/")
    };
    absolute_key
        .strip_suffix(&relative_key)
        .is_some_and(|prefix| prefix.ends_with('/'))
}

fn is_untrusted_project_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("not trusted") || lower.contains("restricted mode")
}

fn is_missing_path_pin_error(msg: &str) -> bool {
    msg.to_ascii_lowercase().contains("not found on path")
}

fn container_folder_name_differs(project_root: &str, native: &NativeMode) -> bool {
    match native {
        NativeMode::Container { name, members }
            if !members.is_empty() && !name.trim().is_empty() =>
        {
            sanitize_slug(basename(project_root)).to_lowercase()
                != sanitize_slug(name).to_lowercase()
        }
        _ => false,
    }
}

/// Filters out single-project entries that are mounted members of an open Container or Attached
/// workspace (OpenIDEA's `host::projects()` includes both window roots and all member roots).
fn top_level_workspace_indices(items: &[(String, NativeMode)]) -> Vec<usize> {
    let mut member_keys: BTreeSet<String> = BTreeSet::new();
    for (_, native) in items {
        match native {
            NativeMode::Container { members, .. } => {
                for m in members {
                    member_keys.insert(path_key(m));
                }
            }
            NativeMode::Attached { members, .. } => {
                for m in members.iter().skip(1) {
                    member_keys.insert(path_key(m));
                }
            }
            NativeMode::Single => {}
        }
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, (root, native))| {
            !matches!(native, NativeMode::Single) || !member_keys.contains(&path_key(root))
        })
        .map(|(i, _)| i)
        .collect()
}

fn notify_permission_required(title: &str, body: &str) {
    let actions = [NotificationAction::new(
        "Open Permissions…",
        "open-permissions",
    )];
    if host::notify_with_actions(NotificationLevel::Warning, title, body, &actions).is_err() {
        host::notify(NotificationLevel::Warning, title, body);
    }
}

impl Plugin for WorkspacePlugin {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        let _ = host::subscribe_paths("files-changed", &[WORKSPACE_FILE]);
        let (_, waiting_for_trust) = self.sync_all_open_workspaces(false, false);
        self.update_trust_retry_timer(waiting_for_trust, false);
        Ok(())
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        let mut force = false;
        let mut should_check = false;
        let mut project_closed = false;
        let mut is_trust_retry = false;
        for ev in events {
            match ev {
                Event::FilesChanged(fc) => {
                    if fc
                        .created
                        .iter()
                        .chain(&fc.modified)
                        .chain(&fc.removed)
                        .any(|p| is_workspace_manifest_path(p))
                    {
                        force = true;
                        should_check = true;
                    }
                }
                Event::ProjectClosed(closed_root) => {
                    let key = path_key(closed_root);
                    self.synced_fingerprints.remove(&key);
                    self.sync_states.remove(&key);
                    self.switched_from.remove(&key);
                    self.trust_retry_attempts = 0;
                    project_closed = true;
                }
                Event::Timer(id) => {
                    if id == TRUST_RETRY_TIMER_ID {
                        is_trust_retry = true;
                    }
                    should_check = true;
                }
                Event::FileOpened(_)
                | Event::EditorFocused(_)
                | Event::VcsChanged(_)
                | Event::Other { .. } => {
                    should_check = true;
                }
                _ => {}
            }
        }
        if project_closed {
            // Same-window project switches close the old project before opening the new one;
            // schedule a follow-up check so the newly opened workspace syncs even if
            // `settings-changed` carries no diff for this window.
            let _ = host::schedule(SYNC_TIMER_ID, 1500);
        }
        if should_check {
            let (changed, waiting_for_trust) =
                if let Ok(Some((project, project_root))) = self.try_active_project(ctx) {
                    let state = self.sync_project_workspace(&project, &project_root, false, force);
                    let settings = Settings::load();
                    let native = read_native_mode(&project, &project_root);
                    let selected = if native.is_container()
                        && self
                            .selected_workspace
                            .as_deref()
                            .is_some_and(|root| self.same_host_path(root, &project_root))
                    {
                        self.workspace_choices(&project_root, &native, &settings)
                            .unwrap_or_default()
                            .into_iter()
                            .find(|choice| self.same_host_path(&choice.root, &project_root))
                    } else {
                        None
                    };
                    if let Some(choice) = selected {
                        let _ = self.sync_selected_workspace_terminal(
                            &project,
                            &project_root,
                            &native,
                            &settings,
                            &choice,
                            false,
                            state.as_ref(),
                        );
                    }
                    self.update_status_bar(&project, &project_root, true);
                    let synced_dir = match &state {
                        Some(SyncState::Synced(dir)) => Some(dir.clone()),
                        None => match self.sync_states.get(&path_key(&project_root)) {
                            Some(SyncState::Synced(dir)) => Some(dir.clone()),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some(dir) = synced_dir {
                        self.maybe_switch_to_named_workspace(&project, &project_root, &dir);
                    }
                    (
                        matches!(state, Some(SyncState::Synced(_))),
                        matches!(state, Some(SyncState::WaitingForTrust)),
                    )
                } else {
                    self.sync_all_open_workspaces(force, true)
                };
            self.update_trust_retry_timer(waiting_for_trust, is_trust_retry);
            if force || changed {
                host::refresh_view(VIEW_ID);
            }
        }
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "open-workspace" => self.cmd_open_workspace(),
            "open-permissions" => {
                host::open_permissions()?;
                Ok(None)
            }
            "add-managed-project" => self.cmd_add_managed_project(ctx, arg),
            "remove-managed-project" => self.cmd_remove_managed_project(ctx),
            "delete-workspace" => self.cmd_delete_workspace(ctx, arg),
            "open-terminal" => self.cmd_open_terminal(ctx, None),
            "attach-all" => self.cmd_attach_all(ctx),
            "create-workspace" => self.cmd_create_workspace(ctx),
            "scaffold-agents" => self.cmd_scaffold_agents(ctx, arg),
            "open-native-workspace" => self.cmd_open_native_workspace(ctx),
            "add-project" => self.cmd_add_project(ctx),
            "set-workspace-root" => self.cmd_set_workspace_root(ctx),
            "reset-workspace" => self.cmd_reset_workspace(ctx),
            "switch-project" => self.cmd_switch_project(ctx),
            "project-terminal" => self.cmd_project_terminal(ctx),
            "git-status" => self.cmd_git_status(ctx),
            "git-pull" => self.cmd_git_pull(ctx),
            "refresh" => self.cmd_refresh(ctx),
            "sync-links" => self.cmd_sync_links(ctx),
            "switch-named-workspace" => self.cmd_switch_named_workspace(ctx),
            "show-info" => self.cmd_show_info(ctx),
            "view-reveal-project" => self.cmd_view_reveal_project(arg),
            "view-attach-project" => self.cmd_view_attach_project(ctx, arg),
            "view-detach-project" => self.cmd_view_detach_project(ctx, arg),
            "view-open-project" => self.cmd_view_open_project(arg, false),
            "view-open-project-new-window" => self.cmd_view_open_project(arg, true),
            "view-open-terminal" => self.cmd_view_open_terminal(ctx, arg),
            "view-remove-managed-project" => self.cmd_view_remove_managed_project(ctx, arg),
            "remove-project" => self.cmd_remove_project(ctx, arg),
            _ => Err(Error::NotFound(format!("unknown command {id}"))),
        }
    }
}

impl Views for WorkspacePlugin {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        ctx: &Invocation,
    ) -> Result<View, Error> {
        if view != VIEW_ID {
            return Err(Error::NotFound(format!("unknown view {view}")));
        }

        let Some((project, project_root)) = self.try_active_project(ctx)? else {
            return Ok(View::message("Open a project to manage its workspace."));
        };

        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let mut choices = self
            .workspace_choices(&project_root, &native, &settings)
            .unwrap_or_default();
        choices.sort_by_key(|choice| choice.name.to_lowercase());
        let _ = self.reconcile_workspace_selection(&project_root, &native, &choices);
        let resolved = self.resolve_workspace(&project_root, &native, &settings);
        // Ensure a newly opened workspace is synced as soon as its sidebar renders (cached O(1) afterwards).
        let active_state = self.sync_project_workspace(&project, &project_root, false, false);
        choices = self
            .workspace_choices(&project_root, &native, &settings)
            .unwrap_or_default();
        choices.sort_by_key(|choice| choice.name.to_lowercase());
        let selected_choice = self.reconcile_workspace_selection(&project_root, &native, &choices);
        if native.is_container()
            && let Some(choice) = selected_choice
                .as_ref()
                .filter(|choice| self.same_host_path(&choice.root, &project_root))
        {
            let _ = self.sync_selected_workspace_terminal(
                &project,
                &project_root,
                &native,
                &settings,
                choice,
                false,
                active_state.as_ref(),
            );
        }
        let (entries, fs_denied) =
            self.load_workspace_projects(&resolved, &project_root, &native, &settings);

        let root_label = workspace_root_label(&native, &resolved.root);
        self.apply_status_bar(root_label, &resolved.root, entries.len(), true);

        let workspace_count = choices.len();
        let total_projects = choices
            .iter()
            .map(|choice| choice.members.len())
            .sum::<usize>();
        self.auto_collapsed = total_projects > AUTO_COLLAPSE_PROJECT_THRESHOLD;

        let mut rows = Vec::new();
        for choice in choices {
            let selected = selected_choice
                .as_ref()
                .is_some_and(|current| paths_equal(&current.root, &choice.root));
            let project_entries = merge_projects(
                Vec::new(),
                &choice.members,
                &[],
                &[],
                None,
                true,
                &settings.project_markers,
                &HostFs,
            );
            let root_key = format!("root:{}", choice.root);
            let root_expanded = if self.expanded.contains(&root_key) {
                true
            } else if self.collapsed.contains(&root_key) {
                false
            } else {
                !self.auto_collapsed
            };
            let root_detail = if project_entries.len() == 1 {
                "1 project".to_owned()
            } else {
                format!("{} projects", project_entries.len())
            };
            let projects = if root_expanded {
                project_entries
                    .into_iter()
                    .map(|entry| workspace_html::ProjectRow {
                        key: workspace_item_key("managed", &choice.root, &entry.path),
                        name: entry.name,
                        detail: self.git_summaries.get(&path_key(&entry.path)).cloned(),
                        editable: true,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let current = native.is_container() && self.same_host_path(&choice.root, &project_root);
            rows.push(workspace_html::WorkspaceRow {
                key: root_key,
                name: choice.name,
                detail: root_detail,
                expanded: root_expanded,
                selected,
                current,
                editable: true,
                projects,
            });
        }

        let mounted_count = entries.iter().filter(|e| e.is_mounted).count();
        let sync_state = self.sync_states.get(&path_key(&project_root));
        let status = match sync_state {
            Some(SyncState::CapabilityDenied(cap)) => format!(
                "{} projects ({} in Project) · grant optional `{cap}` in Settings › Plugins › Workspace for isolated terminal links",
                entries.len(),
                mounted_count
            ),
            Some(SyncState::WaitingForTrust) => format!(
                "{} projects ({} in Project) · trust this project to sync isolated terminal links",
                entries.len(),
                mounted_count
            ),
            Some(SyncState::Failed(err)) => format!(
                "{} projects ({} in Project) · link sync failed ({err})",
                entries.len(),
                mounted_count
            ),
            _ if fs_denied => format!(
                "{} projects ({} in Project) · grant optional `fs.read:~/` for auto-discovery",
                entries.len(),
                mounted_count
            ),
            _ => {
                let workspace_label = if workspace_count == 1 {
                    "workspace"
                } else {
                    "workspaces"
                };
                let project_label = if total_projects == 1 {
                    "project"
                } else {
                    "projects"
                };
                format!("{workspace_count} {workspace_label} · {total_projects} {project_label}")
            }
        };

        let v = View::new(Body::Html(workspace_html::render(&rows)))
            .button(Button::new("git-status", "Refresh Status").icon("refresh"))
            .button(Button::new("git-pull", "Pull Latest Changes").icon("git-pull"))
            .status(&status);

        Ok(v)
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view != VIEW_ID {
            return Err(Error::NotFound(format!("unknown view {view}")));
        }

        match event {
            ViewEvent::Button(id) => match id.as_str() {
                "git-status" => {
                    self.cmd_git_status(ctx)?;
                }
                "git-pull" => {
                    self.cmd_git_pull(ctx)?;
                }
                _ => {}
            },
            ViewEvent::Collapse(key) => {
                self.set_workspace_expanded(&key, false);
            }
            ViewEvent::Expand(key) => {
                self.set_workspace_expanded(&key, true);
            }
            ViewEvent::Message(text) => {
                self.handle_workspace_message(&text, ctx)?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl WorkspacePlugin {
    fn cmd_open_workspace(&self) -> Result<Option<String>, Error> {
        host::refresh_view(VIEW_ID);
        host::reveal_view(VIEW_ID)?;
        Ok(None)
    }

    fn cmd_refresh(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        self.try_background_sync_links(ctx);
        host::refresh_view(VIEW_ID);
        Ok(None)
    }

    fn set_workspace_expanded(&mut self, key: &str, expanded: bool) {
        if expanded {
            self.collapsed.remove(key);
            self.expanded.insert(key.to_owned());
        } else {
            self.expanded.remove(key);
            self.collapsed.insert(key.to_owned());
        }
        host::refresh_view(VIEW_ID);
    }

    fn handle_workspace_message(&mut self, text: &str, ctx: &Invocation) -> Result<(), Error> {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(text) else {
            return Ok(());
        };
        let key = message["key"].as_str().unwrap_or_default();
        match message["action"].as_str() {
            Some("new") => {
                self.cmd_create_workspace(ctx)?;
            }
            Some("add") if !key.is_empty() => {
                self.cmd_add_managed_project(ctx, Some(key))?;
            }
            Some("scaffold") if !key.is_empty() => {
                self.cmd_scaffold_agents(ctx, Some(key))?;
            }
            Some("delete") if !key.is_empty() => {
                self.cmd_delete_workspace(ctx, Some(key))?;
            }
            Some("switch") if !key.is_empty() => {
                if let Some(root) = key.strip_prefix("root:") {
                    self.switch_workspace_root(ctx, root)?;
                }
            }
            Some("remove") if !key.is_empty() => {
                self.cmd_view_remove_managed_project(ctx, Some(key))?;
            }
            Some("toggle") if !key.is_empty() => {
                let expanded = if self.expanded.contains(key) {
                    true
                } else if self.collapsed.contains(key) {
                    false
                } else {
                    !self.auto_collapsed
                };
                self.set_workspace_expanded(key, !expanded);
            }
            _ => {}
        }
        Ok(())
    }

    fn select_workspace_root(&mut self, ctx: &Invocation, root: &str) -> Result<(), Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let choices = self
            .workspace_choices(&project_root, &native, &settings)
            .unwrap_or_default();
        let Some(choice) = choices
            .iter()
            .find(|choice| self.same_host_path(&choice.root, root))
            .cloned()
        else {
            return Ok(());
        };
        self.selected_workspace = Some(choice.root.clone());
        let _ = self.sync_selected_workspace_terminal(
            &project,
            &project_root,
            &native,
            &settings,
            &choice,
            false,
            None,
        );
        Ok(())
    }

    fn switch_workspace_root(&mut self, ctx: &Invocation, root: &str) -> Result<(), Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let choices = self
            .workspace_choices(&project_root, &native, &settings)
            .unwrap_or_default();
        let Some(choice) = choices
            .iter()
            .find(|choice| self.same_host_path(&choice.root, root))
            .cloned()
        else {
            return Ok(());
        };
        if !host::confirm(
            "Switch Workspace",
            &format!(
                "Switch the current window to workspace `{}`? Its projects will replace the current Project view.",
                choice.name
            ),
        )? {
            return Ok(());
        }
        self.select_workspace_root(ctx, root)?;
        self.open_workspace_project(&project, &project_root, &choice)
    }

    fn open_workspace_project(
        &mut self,
        project: &Project,
        project_root: &str,
        choice: &WorkspaceChoice,
    ) -> Result<(), Error> {
        let open_root = if paths_equal(&choice.root, project_root) {
            choice.root.clone()
        } else {
            self.resolve_ui_directory(project, project_root, &choice.root)?
        };
        if !paths_equal(&open_root, project_root) {
            host::open_project(&open_root, false)?;
        }
        Ok(())
    }

    fn reconcile_workspace_selection(
        &mut self,
        project_root: &str,
        native: &NativeMode,
        choices: &[WorkspaceChoice],
    ) -> Option<WorkspaceChoice> {
        let selected = if native.is_container() {
            choices
                .iter()
                .find(|choice| self.same_host_path(&choice.root, project_root))
                .cloned()
        } else {
            None
        }
        .or_else(|| {
            self.selected_workspace
                .as_deref()
                .and_then(|root| {
                    choices
                        .iter()
                        .find(|choice| self.same_host_path(&choice.root, root))
                })
                .cloned()
        })
        .or_else(|| choices.first().cloned());
        self.selected_workspace = selected.as_ref().map(|choice| choice.root.clone());
        selected
    }

    fn workspace_choices(
        &self,
        project_root: &str,
        native: &NativeMode,
        settings: &Settings,
    ) -> Result<Vec<WorkspaceChoice>, Error> {
        let base = absolute_workspace_base_with_home(
            &settings.isolated_dir,
            self.host_home.as_deref(),
        );
        let mut choices = Vec::new();
        let mut read_error = None;
        match host::fs::read_dir(&base) {
            Ok(entries) => {
                for entry in entries {
                    if !matches!(entry.kind, FileKind::Directory | FileKind::Symlink) {
                        continue;
                    }
                    let root = join_path(&base, &entry.name);
                    let Ok(raw) = host::fs::read_file(&join_path(&root, WORKSPACE_FILE)) else {
                        continue;
                    };
                    if let Some(NativeMode::Container { name, members }) =
                        parse_workspace_json(&root, &raw)
                    {
                        choices.push(WorkspaceChoice {
                            name: if name.trim().is_empty() {
                                basename(&root).to_owned()
                            } else {
                                name
                            },
                            root,
                            members: members.to_vec(),
                        });
                    }
                }
            }
            Err(Error::NotFound(_)) => {}
            Err(error) => read_error = Some(error),
        }

        if let NativeMode::Container { name, members } = native {
            let root = absolute_workspace_base_with_home(project_root, self.host_home.as_deref());
            if !choices
                .iter()
                .any(|choice| self.same_host_path(&choice.root, &root))
            {
                choices.push(WorkspaceChoice {
                    root: root.clone(),
                    name: if name.trim().is_empty() {
                        basename(&root).to_owned()
                    } else {
                        name.clone()
                    },
                    members: members.clone(),
                });
            }
        }
        choices.sort_by_key(|choice| choice.name.to_lowercase());
        if choices.is_empty()
            && let Some(error) = read_error
        {
            return Err(error);
        }
        Ok(choices)
    }

    fn pick_workspace(
        &self,
        title: &str,
        choices: &[WorkspaceChoice],
    ) -> Result<Option<WorkspaceChoice>, Error> {
        if choices.is_empty() {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                "Create a workspace first.",
            );
            return Ok(None);
        }
        let items: Vec<PickItem> = choices
            .iter()
            .map(|choice| {
                let detail = if choice.members.len() == 1 {
                    "1 project".to_owned()
                } else {
                    format!("{} projects", choice.members.len())
                };
                PickItem::new(&choice.root, &choice.name).description(&detail)
            })
            .collect();
        let Some(selected) = host::pick(title, &items)? else {
            return Ok(None);
        };
        Ok(choices
            .iter()
            .find(|choice| self.same_host_path(&choice.root, &selected))
            .cloned())
    }

    fn save_workspace_choice(
        &mut self,
        project: &Project,
        project_root: &str,
        choice: &WorkspaceChoice,
        members: Vec<String>,
    ) -> Result<bool, Error> {
        let native = read_native_mode(project, project_root);
        let active_container =
            native.is_container() && self.same_host_path(&choice.root, project_root);
        if active_container {
            for path in &members {
                if choice.members.iter().any(|member| paths_equal(member, path)) {
                    continue;
                }
                if !self.attach_folder_to_project_view(path)? {
                    return Ok(false);
                }
            }
            for path in &choice.members {
                if members.iter().any(|member| paths_equal(member, path)) {
                    continue;
                }
                if !self.execute_ide_action(
                    "workspace.removeProject",
                    Some(path),
                    "remove projects from the Project panel",
                )? {
                    return Ok(false);
                }
            }
        }
        let workspace_json = if active_container {
            None
        } else {
            Some(
                serde_json::to_string_pretty(&serde_json::json!({
                    "version": 1,
                    "name": choice.name,
                    "projects": members,
                }))
                .map_err(|error| Error::Failed(error.to_string()))?,
            )
        };
        for added in state::get_added_projects(&choice.root) {
            if !members.iter().any(|member| paths_equal(member, &added)) {
                state::remove_added_project(&choice.root, &added);
            }
        }
        let plan = ProjectionPlan {
            container_root: None,
            dir: choice.root.clone(),
            links: assign_link_names(&members),
            workspace_json,
        };
        let state = self.sync_projection(project, project_root, &plan, true, true);
        if !matches!(state, SyncState::Synced(_)) {
            return Ok(false);
        }
        let key = path_key(&choice.root);
        self.synced_fingerprints
            .insert(key.clone(), fingerprint(&plan));
        self.sync_states.insert(key, state);
        host::refresh_view(VIEW_ID);
        Ok(true)
    }

    fn resolve_ui_directory(
        &mut self,
        project: &Project,
        project_root: &str,
        path: &str,
    ) -> Result<String, Error> {
        let path = normalize_path(path);
        let relative = if path == "~" {
            Some("")
        } else {
            path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\"))
        };
        let Some(relative) = relative else {
            return Ok(path.to_owned());
        };
        if self.host_home.is_none() {
            let result = if root::is_windows_path(project_root) {
                project.run_process(
                    "powershell",
                    &[
                        "-NoProfile".into(),
                        "-NonInteractive".into(),
                        "-Command".into(),
                        "[Environment]::GetFolderPath('UserProfile')".into(),
                    ],
                    None,
                )
            } else {
                project.run_process("sh", &["-c".into(), "printf '%s' \"$HOME\"".into()], None)
            };
            let out = result?;
            if out.status != Some(0) {
                let detail = if out.stderr.trim().is_empty() {
                    format!("process exited with {:?}", out.status)
                } else {
                    out.stderr.trim().to_owned()
                };
                return Err(Error::Failed(format!(
                    "failed to resolve host home directory: {detail}"
                )));
            }
            let home = normalize_path(out.stdout.trim()).to_owned();
            if home.is_empty() {
                return Err(Error::Failed(
                    "failed to resolve host home directory: empty path".into(),
                ));
            }
            self.host_home = Some(home);
        }
        let home = self.host_home.as_deref().expect("host home initialized");
        Ok(if relative.is_empty() {
            home.to_owned()
        } else {
            join_path(home, relative)
        })
    }

    fn cmd_add_managed_project(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let choices = self.workspace_choices(&project_root, &native, &settings)?;
        let choice = match arg {
            Some(key) => {
                let root = key.strip_prefix("root:").unwrap_or(key);
                choices
                    .iter()
                    .find(|choice| self.same_host_path(&choice.root, root))
                    .cloned()
            }
            None => self.pick_workspace("Add Project to Workspace", &choices)?,
        };
        let Some(choice) = choice else {
            return Ok(None);
        };
        let initial = self.resolve_ui_directory(&project, &project_root, &choice.root)?;
        let Some(selected) =
            host::pick_directory(&format!("Add Project to `{}`", choice.name), Some(&initial))?
        else {
            return Ok(None);
        };
        let path = normalize_path(&selected).to_owned();
        if choice
            .members
            .iter()
            .any(|member| paths_equal(member, &path))
        {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                "That project is already in this workspace.",
            );
            return Ok(None);
        }
        let mut members = choice.members.clone();
        members.push(path.clone());
        if self.save_workspace_choice(&project, &project_root, &choice, members)? {
            if settings.auto_attach_added
                && !native.is_container()
                && !native.is_mounted(&path, &project_root)
            {
                self.attach_folder_to_project_view(&path)?;
            }
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                &format!("Added `{}` to `{}`.", basename(&path), choice.name),
            );
            return Ok(Some(path));
        }
        Ok(None)
    }

    fn cmd_remove_managed_project(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let choices = self.workspace_choices(&project_root, &native, &settings)?;
        let Some(choice) = self.pick_workspace("Remove Project from Workspace", &choices)? else {
            return Ok(None);
        };
        if choice.members.is_empty() {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                "This workspace has no projects.",
            );
            return Ok(None);
        }
        let items: Vec<PickItem> = choice
            .members
            .iter()
            .map(|path| PickItem::new(path, basename(path)).description(path))
            .collect();
        let Some(selected) = host::pick(&format!("Remove Project from `{}`", choice.name), &items)?
        else {
            return Ok(None);
        };
        let members: Vec<String> = choice
            .members
            .iter()
            .filter(|path| !paths_equal(path, &selected))
            .cloned()
            .collect();
        if self.save_workspace_choice(&project, &project_root, &choice, members)? {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                &format!("Removed `{}` from `{}`.", basename(&selected), choice.name),
            );
            return Ok(Some(selected));
        }
        Ok(None)
    }

    fn cmd_view_remove_managed_project(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let Some(key) = arg else { return Ok(None) };
        let Some((workspace_root, path)) = parse_managed_item_key(key) else {
            return Ok(None);
        };
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let choices = self.workspace_choices(&project_root, &native, &settings)?;
        let Some(choice) = choices
            .into_iter()
            .find(|choice| self.same_host_path(&choice.root, &workspace_root))
        else {
            return Ok(None);
        };
        if !choice
            .members
            .iter()
            .any(|member| paths_equal(member, &path))
        {
            return Ok(None);
        }
        let remaining: Vec<String> = choice
            .members
            .iter()
            .filter(|member| !paths_equal(member, &path))
            .cloned()
            .collect();
        if self.save_workspace_choice(&project, &project_root, &choice, remaining)? {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                &format!("Removed `{}` from `{}`.", basename(&path), choice.name),
            );
            return Ok(Some(path));
        }
        Ok(None)
    }

    fn cmd_delete_workspace(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let base = absolute_workspace_base(&settings.isolated_dir);
        let choices: Vec<WorkspaceChoice> = self
            .workspace_choices(&project_root, &native, &settings)?
            .into_iter()
            .filter(|choice| is_managed_isolated_dir(&choice.root, &base))
            .collect();
        let choice = match arg {
            Some(key) => {
                let root = key.strip_prefix("root:").unwrap_or(key);
                choices
                    .iter()
                    .find(|choice| self.same_host_path(&choice.root, root))
                    .cloned()
            }
            None => self.pick_workspace("Delete Workspace", &choices)?,
        };
        let Some(choice) = choice else {
            return Ok(None);
        };
        let confirmed = host::confirm(
            "Delete Workspace",
            &format!(
                "Delete `{}`? Only its managed project links and workspace manifest will be removed. Original projects stay untouched.",
                choice.name
            ),
        )?;
        if !confirmed {
            return Ok(None);
        }

        let deleting_active = paths_equal(&project_root, &choice.root);
        let fallback = if deleting_active {
            choices
                .iter()
                .find(|candidate| !paths_equal(&candidate.root, &choice.root))
                .map(|candidate| candidate.root.clone())
                .or_else(|| choice.members.first().cloned())
        } else {
            None
        };
        if deleting_active && fallback.is_none() {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                "Add a project or create another workspace before deleting the active empty workspace.",
            );
            return Ok(None);
        }

        let is_win = is_windows_create(&project_root, &choice.root, &[]);
        let sh_args = delete_workspace_command_args(&choice.root);
        let run_result = if is_win {
            let (args, stdin) = delete_workspace_powershell_command(&choice.root);
            match project.run_process("powershell", &args, Some(&stdin)) {
                Err(Error::NotFound(_)) | Err(Error::Denied(_)) => {
                    project.run_process("sh", &sh_args, None)
                }
                result => result,
            }
        } else {
            project.run_process("sh", &sh_args, None)
        };

        match run_result {
            Ok(out) if out.status == Some(0) => {
                let key = path_key(&choice.root);
                self.synced_fingerprints.remove(&key);
                self.sync_states.remove(&key);
                if self
                    .selected_workspace
                    .as_deref()
                    .is_some_and(|root| paths_equal(root, &choice.root))
                {
                    self.selected_workspace = None;
                }
                host::refresh_view(VIEW_ID);
                host::notify(
                    NotificationLevel::Info,
                    "Workspace",
                    &format!(
                        "Deleted workspace `{}`. Original projects were not changed.",
                        choice.name
                    ),
                );
                if let Some(fallback) = fallback {
                    host::open_project(&fallback, false)?;
                }
                Ok(Some(choice.root))
            }
            Ok(out) => {
                let message = if out.stderr.trim().is_empty() {
                    format!("process exited with {:?}", out.status)
                } else {
                    out.stderr.trim().to_owned()
                };
                Err(Error::Failed(message))
            }
            Err(error) => {
                host::notify(
                    NotificationLevel::Warning,
                    "Workspace: Delete Failed",
                    &error.to_string(),
                );
                Ok(None)
            }
        }
    }

    fn try_active_project(&self, ctx: &Invocation) -> Result<Option<(Project, String)>, Error> {
        let Some(project) = ctx.project().or_else(host::invoking_project) else {
            return Ok(None);
        };
        let root = project.root()?;
        Ok(Some((project, root)))
    }

    fn active_project(&self, ctx: &Invocation) -> Result<(Project, String), Error> {
        self.try_active_project(ctx)?
            .ok_or_else(|| Error::Failed("no project is open in this window".into()))
    }

    fn same_host_path(&self, a: &str, b: &str) -> bool {
        if paths_equal(a, b) {
            return true;
        }
        if let Some(home) = self.host_home.as_deref() {
            return paths_equal(&expand_home(a, home), &expand_home(b, home));
        }
        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            return paths_equal(&expand_home(a, &home), &expand_home(b, &home));
        }
        if root::is_windows_path(a) || root::is_windows_path(b) {
            return false;
        }
        home_relative_matches_absolute(a, b) || home_relative_matches_absolute(b, a)
    }

    fn resolve_workspace(
        &self,
        project_root: &str,
        native: &NativeMode,
        settings: &Settings,
    ) -> Resolved {
        if native.is_container() {
            return Resolved {
                root: normalize_path(project_root).to_owned(),
                source: Source::NativeContainer,
            };
        }
        if let Some(custom) = state::get_custom_root(project_root) {
            return Resolved {
                root: custom,
                source: Source::Custom,
            };
        }
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok()
            .filter(|h| root::is_within(project_root, h));
        resolve_root(
            project_root,
            home.as_deref(),
            &settings.marker,
            settings.max_levels_up,
            &HostFs,
        )
    }

    /// Loads merged workspace projects (auto-discovered + natively mounted + manually added - hidden).
    /// Returns `(projects, fs_read_was_denied)`.
    fn load_workspace_projects(
        &self,
        resolved: &Resolved,
        project_root: &str,
        native: &NativeMode,
        settings: &Settings,
    ) -> (Vec<ProjectEntry>, bool) {
        let added = state::get_added_projects(&resolved.root);
        let hidden = state::get_hidden_projects(&resolved.root);

        let current_for_discovery = if native.is_container() {
            None
        } else {
            Some(project_root)
        };

        let include_symlinks = !native.is_container();
        let (mut discovered, fs_denied) = match discover_projects(
            &resolved.root,
            current_for_discovery,
            &settings.project_markers,
            include_symlinks,
            &HostFs,
        ) {
            Ok(list) => (list, false),
            Err(DirError::Denied(_)) => (Vec::new(), true),
            Err(DirError::Other(_)) => (Vec::new(), false),
        };

        // On Windows, NTFS directory junctions may report as `FileKind::Directory` in `read_dir`.
        // In a standalone Container Workspace whose direct children are exclusively projected links
        // to external member projects, drop those link entries so members are not duplicated.
        if native.is_container() && !discovered.is_empty() {
            let external_links: BTreeSet<String> = assign_link_names(native.members())
                .into_iter()
                .filter(|(name, target)| {
                    let child_path = join_path(&resolved.root, name);
                    !paths_equal(&child_path, target)
                })
                .map(|(name, _)| name.to_lowercase())
                .collect();
            if !external_links.is_empty()
                && discovered
                    .iter()
                    .all(|entry| external_links.contains(&entry.name.to_lowercase()))
            {
                discovered.clear();
            }
        }

        let merged = merge_projects(
            discovered,
            native.members(),
            &added,
            &hidden,
            Some(project_root),
            native.is_container(),
            &settings.project_markers,
            &HostFs,
        );
        (merged, fs_denied)
    }

    fn execute_ide_action(
        &self,
        action: &str,
        arg: Option<&str>,
        purpose: &str,
    ) -> Result<bool, Error> {
        match host::execute_command(action, arg) {
            Ok(_) => Ok(true),
            Err(Error::Denied(_)) => {
                host::notify(
                    NotificationLevel::Warning,
                    "Workspace: Permission Required",
                    &format!(
                        "Grant `ide.commands` in Settings › Plugins › Workspace to {purpose}."
                    ),
                );
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    fn open_terminal_at(&self, dir: &str) -> Result<bool, Error> {
        match host::execute_command("terminal.openAt", Some(dir)) {
            Ok(_) => Ok(true),
            Err(Error::Denied(_)) => {
                host::notify(
                    NotificationLevel::Warning,
                    "Workspace: Permission Required",
                    "Grant `ide.commands` in Settings › Plugins › Workspace to open terminals at the workspace root. Alternatively, set Settings › Tools › Terminal › Start directory to `..`.",
                );
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    fn attach_folder_to_project_view(&self, path: &str) -> Result<bool, Error> {
        let ok = self.execute_ide_action(
            "project.attachFolder",
            Some(path),
            "attach projects into the Project panel",
        )?;
        if ok {
            host::refresh_view(VIEW_ID);
        }
        Ok(ok)
    }

    fn maybe_notify_fallback_hint(&self, resolved: &Resolved, marker: &str) {
        if resolved.source != Source::ParentFallback {
            return;
        }
        let already_shown =
            matches!(host::storage::get(FALLBACK_HINT_KEY), Ok(Some(v)) if v == "1");
        if already_shown {
            return;
        }
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            &format!(
                "Using parent directory `{}`. Pin a root in the Workspace panel or create `{marker}`.",
                resolved.root
            ),
        );
        let _ = host::storage::set(FALLBACK_HINT_KEY, "1");
    }

    fn sync_all_open_workspaces(&mut self, force: bool, interactive_event: bool) -> (bool, bool) {
        let Ok(open_projects) = host::projects() else {
            return (false, false);
        };
        // OpenIDEA's `host::projects()` returns both top-level window roots AND every mounted
        // workspace member root (sorted alphabetically). Filter out member roots owned by an
        // open Container/Attached workspace so we only sync top-level workspaces and never let
        // a member clobber the global status bar.
        let mut loaded: Vec<(Project, String, NativeMode)> =
            Vec::with_capacity(open_projects.len());
        for project in open_projects {
            if let Ok(project_root) = project.root() {
                let native = read_native_mode(&project, &project_root);
                loaded.push((project, project_root, native));
            }
        }
        let meta: Vec<(String, NativeMode)> = loaded
            .iter()
            .map(|(_, root, native)| (root.clone(), native.clone()))
            .collect();
        let top_indices = top_level_workspace_indices(&meta);
        let single_window = top_indices.len() == 1;
        let mut any_synced = false;
        let mut any_waiting = false;
        let mut status_updated = false;
        for &idx in &top_indices {
            let (project, project_root, native) = &loaded[idx];
            let state = self.sync_project_workspace(project, project_root, false, force);
            match &state {
                Some(SyncState::Synced(dir)) => {
                    any_synced = true;
                    if interactive_event && single_window {
                        self.maybe_switch_to_named_workspace(project, project_root, dir);
                    }
                }
                Some(SyncState::WaitingForTrust) => any_waiting = true,
                None if interactive_event && single_window => {
                    if let Some(SyncState::Synced(dir)) =
                        self.sync_states.get(&path_key(project_root)).cloned()
                    {
                        self.maybe_switch_to_named_workspace(project, project_root, &dir);
                    }
                }
                _ => {}
            }
            if !status_updated && !matches!(native, NativeMode::Single) {
                self.update_status_bar(project, project_root, false);
                status_updated = true;
            }
        }
        if !status_updated && let Some(&first_idx) = top_indices.first() {
            let (project, project_root, _) = &loaded[first_idx];
            self.update_status_bar(project, project_root, false);
        }
        (any_synced, any_waiting)
    }

    /// When a native Container Workspace lives in a generic folder whose name differs from its
    /// configured workspace name (e.g. `D:\workspace` named `"my-ws"`), OpenIDEA's default `Local`
    /// terminal tab hardcodes `newTab(project.root)` and ignores `settings.toml` `startDirectory`.
    /// Switching the window to the materialized `~/.openidea/workspaces/<name>` directory makes
    /// BOTH `pwd` (`<name>`) and `ls` (all configured projects) work in every terminal tab.
    fn maybe_switch_to_named_workspace(
        &mut self,
        project: &Project,
        project_root: &str,
        synced_dir: &str,
    ) {
        let settings = Settings::load();
        let native = read_native_mode(project, project_root);
        if !container_folder_name_differs(project_root, &native)
            || paths_equal(synced_dir, project_root)
        {
            return;
        }
        let key = path_key(project_root);
        if !self.switched_from.insert(key) {
            return;
        }
        let name = workspace_root_label(&native, project_root);
        if settings.auto_switch_named_workspace {
            match host::open_project(synced_dir, false) {
                Ok(()) => {
                    host::notify(
                        NotificationLevel::Info,
                        "Workspace",
                        &format!(
                            "Switched to named workspace `{name}` (`{synced_dir}`) so built-in terminals start with `pwd` = `{name}` and `ls` lists your configured projects."
                        ),
                    );
                    return;
                }
                Err(_) => {}
            }
        }
        let actions = [NotificationAction::new(
            format!("Switch to {name}"),
            "switch-named-workspace",
        )];
        let body = format!(
            "Synced `{name}` at `{synced_dir}`. Switch to this workspace folder so built-in terminals show `pwd` = `{name}`."
        );
        if host::notify_with_actions(NotificationLevel::Info, "Workspace", &body, &actions).is_err()
        {
            host::notify(NotificationLevel::Info, "Workspace", &body);
        }
    }

    fn update_trust_retry_timer(&mut self, waiting_for_trust: bool, is_trust_retry: bool) {
        if waiting_for_trust {
            if is_trust_retry {
                self.trust_retry_attempts = self.trust_retry_attempts.saturating_add(1);
                if self.trust_retry_attempts < MAX_TRUST_RETRIES {
                    let _ = host::schedule(TRUST_RETRY_TIMER_ID, 2500);
                }
            } else if self.trust_retry_attempts == 0 {
                self.trust_retry_attempts = 1;
                let _ = host::schedule(TRUST_RETRY_TIMER_ID, 2500);
            }
        } else if self.trust_retry_attempts > 0 {
            self.trust_retry_attempts = 0;
            host::cancel_schedule(TRUST_RETRY_TIMER_ID);
        }
    }

    fn update_status_bar(&self, project: &Project, project_root: &str, per_window: bool) {
        let settings = Settings::load();
        let native = read_native_mode(project, project_root);
        let resolved = self.resolve_workspace(project_root, &native, &settings);
        let (entries, _) =
            self.load_workspace_projects(&resolved, project_root, &native, &settings);
        let name = workspace_root_label(&native, &resolved.root);
        self.apply_status_bar(name, &resolved.root, entries.len(), per_window);
    }

    fn apply_status_bar(&self, name: &str, root_path: &str, count: usize, per_window: bool) {
        let text = if count > 0 {
            format!("Workspace: {name} ({count})")
        } else {
            format!("Workspace: {name}")
        };
        let tooltip = format!(
            "Workspace `{name}` ({count} project(s)) · {root_path} · Click to open Workspace panel (Meta+Alt+Shift+T for Workspace Terminal)"
        );
        let item = StatusItem {
            text,
            tooltip: Some(tooltip),
            command: Some("open-workspace".into()),
        };
        if per_window {
            if host::set_window_status_item(STATUS_ITEM_ID, &item).is_err() {
                host::set_status_item(STATUS_ITEM_ID, &item);
            }
        } else {
            host::set_status_item(STATUS_ITEM_ID, &item);
        }
    }

    /// Syncs project links (POSIX symlinks or Windows directory junctions) and updates
    /// `.openidea/settings.toml` `[terminal] startDirectory` for Container and multi-root
    /// Attached workspaces.
    /// When `force == false`, skips running the host shell if the exact fingerprint was already synced.
    fn sync_project_workspace(
        &mut self,
        project: &Project,
        project_root: &str,
        notify_if_denied: bool,
        force: bool,
    ) -> Option<SyncState> {
        let settings = Settings::load();
        let native = read_native_mode(project, project_root);
        let resolved = self.resolve_workspace(project_root, &native, &settings);
        let key = path_key(project_root);
        let Some(plan) = self.compute_projection(&resolved, project_root, &native, &settings)
        else {
            self.synced_fingerprints.remove(&key);
            self.sync_states.remove(&key);
            if self.selected_workspace.is_none() {
                maybe_clear_managed_terminal_setting(project, &settings.isolated_dir);
            }
            return None;
        };
        let fp = fingerprint(&plan);
        if !force && self.synced_fingerprints.get(&key).map(String::as_str) == Some(fp.as_str()) {
            return None;
        }
        let should_notify = notify_if_denied
            || (!self.shell_permission_hint_shown && should_sync_terminal_setting(&native));
        let state = self.sync_projection(project, project_root, &plan, should_notify, false);
        self.sync_states.insert(key.clone(), state.clone());
        match &state {
            SyncState::Synced(dir) => {
                self.synced_fingerprints.insert(key, fp);
                if self.selected_workspace.is_none() {
                    if should_sync_terminal_setting(&native) && !paths_equal(dir, project_root) {
                        sync_container_terminal_setting(project, dir);
                    } else if !should_sync_terminal_setting(&native) {
                        maybe_clear_managed_terminal_setting(project, &settings.isolated_dir);
                    }
                }
            }
            SyncState::CapabilityDenied(_) => {
                self.shell_permission_hint_shown = true;
            }
            SyncState::WaitingForTrust | SyncState::Failed(_) => {}
        }
        Some(state)
    }

    fn sync_selected_workspace_terminal(
        &mut self,
        project: &Project,
        project_root: &str,
        native: &NativeMode,
        settings: &Settings,
        choice: &WorkspaceChoice,
        force: bool,
        active_state: Option<&SyncState>,
    ) -> String {
        let key = path_key(&choice.root);
        let is_active_container =
            native.is_container() && self.same_host_path(&choice.root, project_root);
        let target = if is_active_container
            && !force
            && let Some(state) = active_state
        {
            match state {
                SyncState::Synced(dir) => dir.clone(),
                SyncState::Failed(_)
                | SyncState::CapabilityDenied(_)
                | SyncState::WaitingForTrust => choice.root.clone(),
            }
        } else {
            let plan = if is_active_container {
                let resolved = self.resolve_workspace(project_root, native, settings);
                self.compute_projection(&resolved, project_root, native, settings)
            } else {
                Some(ProjectionPlan {
                    container_root: None,
                    dir: choice.root.clone(),
                    links: assign_link_names(&choice.members),
                    workspace_json: None,
                })
            };
            let Some(plan) = plan else {
                self.synced_fingerprints.remove(&key);
                self.sync_states.remove(&key);
                sync_container_terminal_setting(project, &choice.root);
                return choice.root.clone();
            };
            let fp = fingerprint(&plan);
            let cached_dir = if !force
                && self.synced_fingerprints.get(&key).map(String::as_str) == Some(fp.as_str())
            {
                match self.sync_states.get(&key) {
                    Some(SyncState::Synced(dir)) => Some(dir.clone()),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(dir) = cached_dir {
                dir
            } else {
                let state = self.sync_projection(project, project_root, &plan, true, true);
                self.sync_states.insert(key.clone(), state.clone());
                match state {
                    SyncState::Synced(dir) => {
                        self.synced_fingerprints.insert(key, fp);
                        dir
                    }
                    SyncState::Failed(_)
                    | SyncState::CapabilityDenied(_)
                    | SyncState::WaitingForTrust => {
                        self.synced_fingerprints.remove(&key);
                        choice.root.clone()
                    }
                }
            }
        };
        sync_container_terminal_setting(project, &target);
        target
    }

    fn cmd_open_terminal(
        &mut self,
        ctx: &Invocation,
        selected_root: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let choices = self
            .workspace_choices(&project_root, &native, &settings)
            .unwrap_or_default();
        let selected = if let Some(root) = selected_root {
            let Some(choice) = choices
                .iter()
                .find(|choice| self.same_host_path(&choice.root, root))
                .cloned()
            else {
                return Ok(None);
            };
            let changed = self
                .selected_workspace
                .as_deref()
                .map_or(true, |current| !paths_equal(current, &choice.root));
            self.selected_workspace = Some(choice.root.clone());
            if changed {
                host::refresh_view(VIEW_ID);
            }
            Some(choice)
        } else {
            self.reconcile_workspace_selection(&project_root, &native, &choices)
        };

        if let Some(choice) = selected {
            let target = self.sync_selected_workspace_terminal(
                &project,
                &project_root,
                &native,
                &settings,
                &choice,
                true,
                None,
            );
            if !self.open_terminal_at(&target)? {
                return Ok(None);
            }
            return Ok(Some(target));
        }

        let resolved = self.resolve_workspace(&project_root, &native, &settings);
        let target_dir = match self.compute_projection(&resolved, &project_root, &native, &settings)
        {
            Some(plan) => {
                let state = self.sync_projection(&project, &project_root, &plan, true, true);
                let key = path_key(&project_root);
                self.sync_states.insert(key.clone(), state.clone());
                match state {
                    SyncState::Synced(dir) => {
                        self.synced_fingerprints.insert(key, fingerprint(&plan));
                        if should_sync_terminal_setting(&native)
                            && !paths_equal(&dir, &project_root)
                        {
                            sync_container_terminal_setting(&project, &dir);
                        }
                        dir
                    }
                    _ => resolved.root.clone(),
                }
            }
            None => resolved.root.clone(),
        };

        if !self.open_terminal_at(&target_dir)? {
            return Ok(None);
        }
        self.maybe_notify_fallback_hint(&resolved, &settings.marker);
        Ok(Some(target_dir))
    }

    fn cmd_create_workspace(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();

        let Some(raw_name) = host::input("New Workspace Name", None)? else {
            return Ok(None);
        };
        let name = raw_name.trim().to_owned();
        if name.is_empty() {
            host::notify(
                NotificationLevel::Warning,
                "Workspace",
                "Workspace name cannot be empty.",
            );
            return Ok(None);
        }

        let selected_paths: Vec<String> = Vec::new();

        let slug = sanitize_slug(&name);
        let target_dir = join_path(normalize_path(&settings.isolated_dir), &slug);
        let links = assign_link_names(&selected_paths);
        let ws_json = serde_json::to_string_pretty(&serde_json::json!({
            "version": 1,
            "name": name,
            "projects": selected_paths,
        }))
        .map_err(|e| Error::Failed(e.to_string()))?;

        let is_win = is_windows_create(&project_root, &target_dir, &links);
        let run_result = if is_win {
            // Extend OpenIDEA's default 5s command timeout to the 60s background budget
            // so cold-starting Windows PowerShell 5.1 under AV/Defender never times out.
            let _task = host::begin_task("Workspace: Creating isolated workspace", false);
            let (ps_args, ps_stdin) =
                create_workspace_powershell_command(&target_dir, &ws_json, &links);
            match project.run_process("powershell", &ps_args, Some(&ps_stdin)) {
                Ok(out) => Ok(out),
                Err(Error::Denied(msg)) if is_untrusted_project_error(&msg) => {
                    Err(Error::Denied(msg))
                }
                Err(Error::Denied(cap)) => {
                    let sh_args = create_workspace_command_args(&target_dir, &links);
                    match project.run_process("sh", &sh_args, Some(&ws_json)) {
                        Ok(out) => Ok(out),
                        Err(_) => Err(Error::Denied(cap)),
                    }
                }
                Err(Error::NotFound(_)) => {
                    let sh_args = create_workspace_command_args(&target_dir, &links);
                    project.run_process("sh", &sh_args, Some(&ws_json))
                }
                Err(e) => Err(e),
            }
        } else {
            let args = create_workspace_command_args(&target_dir, &links);
            project.run_process("sh", &args, Some(&ws_json))
        };

        let created_dir = match run_result {
            Ok(out) if out.status == Some(0) => {
                let printed = out.stdout.trim();
                if printed.is_empty() {
                    target_dir.clone()
                } else {
                    normalize_path(printed).to_owned()
                }
            }
            Ok(out) => {
                let msg = if !out.stderr.trim().is_empty() {
                    out.stderr.trim().to_owned()
                } else {
                    format!("process exited with {:?}", out.status)
                };
                return Err(Error::Failed(format!("failed to create workspace: {msg}")));
            }
            Err(Error::Denied(msg)) if is_untrusted_project_error(&msg) => {
                host::notify(
                    NotificationLevel::Warning,
                    "Workspace: Project Trust Required",
                    "Trust the current project in OpenIDEA before creating an isolated workspace.",
                );
                return Ok(None);
            }
            Err(Error::Denied(_)) => {
                let cap = if is_win {
                    "process:powershell"
                } else {
                    "process:sh"
                };
                notify_permission_required(
                    "Workspace: Permission Required",
                    &format!(
                        "Grant `{cap}` in Settings › Plugins › Workspace to create isolated workspaces."
                    ),
                );
                return Ok(None);
            }
            Err(e) => return Err(e),
        };

        self.cache_host_home_from_resolved_dir(&target_dir, &created_dir);

        let scaffold_note = if settings.auto_scaffold_agents_md {
            match self.scaffold_agents_in_dir(&project, &project_root, &created_dir, &name) {
                Ok((created, skipped)) if created > 0 && skipped == 0 => {
                    " Initialized AGENTS.md scaffold."
                }
                Ok((created, skipped)) if created > 0 => {
                    host::notify(
                        NotificationLevel::Info,
                        "Workspace",
                        &format!(
                            "AGENTS.md scaffold in `{name}`: {created} created, {skipped} existing preserved."
                        ),
                    );
                    ""
                }
                Ok(_) => "",
                Err(e) => {
                    host::notify(
                        NotificationLevel::Warning,
                        "Workspace",
                        &format!("Workspace `{name}` was created, but AGENTS.md scaffold failed: {e}"),
                    );
                    ""
                }
            }
        } else {
            ""
        };

        host::refresh_view(VIEW_ID);
        let _ = host::reveal_view(VIEW_ID);
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            &format!(
                "Created workspace `{name}` at `{created_dir}` with {} project(s).{scaffold_note}",
                links.len()
            ),
        );
        Ok(Some(created_dir))
    }

    fn scaffold_agents_in_dir(
        &self,
        project: &Project,
        project_root: &str,
        workspace_dir: &str,
        workspace_name: &str,
    ) -> Result<(usize, usize), Error> {
        let is_win = is_windows_create(project_root, workspace_dir, &[]);
        let run_result = if is_win {
            let _task = host::begin_task("Workspace: Initializing AGENTS.md scaffold", false);
            let (ps_args, ps_stdin) =
                scaffold_agents_powershell_command(workspace_dir, workspace_name);
            match project.run_process("powershell", &ps_args, Some(&ps_stdin)) {
                Ok(out) => Ok(out),
                Err(Error::Denied(msg)) if is_untrusted_project_error(&msg) => {
                    Err(Error::Denied(msg))
                }
                Err(Error::Denied(cap)) => {
                    let (sh_args, sh_stdin) =
                        scaffold_agents_command(workspace_dir, workspace_name);
                    match project.run_process("sh", &sh_args, Some(&sh_stdin)) {
                        Ok(out) => Ok(out),
                        Err(_) => Err(Error::Denied(cap)),
                    }
                }
                Err(Error::NotFound(_)) => {
                    let (sh_args, sh_stdin) =
                        scaffold_agents_command(workspace_dir, workspace_name);
                    project.run_process("sh", &sh_args, Some(&sh_stdin))
                }
                Err(e) => Err(e),
            }
        } else {
            let (sh_args, sh_stdin) = scaffold_agents_command(workspace_dir, workspace_name);
            project.run_process("sh", &sh_args, Some(&sh_stdin))
        };

        match run_result {
            Ok(out) if out.status == Some(0) => {
                Ok(parse_scaffold_counts(&out.stdout).unwrap_or((0, 0)))
            }
            Ok(out) => {
                let msg = if !out.stderr.trim().is_empty() {
                    out.stderr.trim().to_owned()
                } else {
                    format!("process exited with {:?}", out.status)
                };
                Err(Error::Failed(msg))
            }
            Err(e) => Err(e),
        }
    }

    fn cmd_scaffold_agents(
        &self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let choices = self.workspace_choices(&project_root, &native, &settings)?;
        let choice = match arg {
            Some(key) => {
                let root = key.strip_prefix("root:").unwrap_or(key);
                choices
                    .iter()
                    .find(|choice| self.same_host_path(&choice.root, root))
                    .cloned()
            }
            None => self.pick_workspace("Initialize AGENTS.md Scaffold", &choices)?,
        };
        let Some(choice) = choice else {
            return Ok(None);
        };

        let is_win = is_windows_create(&project_root, &choice.root, &[]);
        match self.scaffold_agents_in_dir(&project, &project_root, &choice.root, &choice.name) {
            Ok((created, skipped)) => {
                let msg = if created > 0 && skipped == 0 {
                    format!(
                        "Initialized AGENTS.md scaffold in `{}` ({created} files created).",
                        choice.name
                    )
                } else if created > 0 {
                    format!(
                        "Updated AGENTS.md scaffold in `{}` ({created} created, {skipped} existing preserved).",
                        choice.name
                    )
                } else {
                    format!(
                        "AGENTS.md scaffold is already present in `{}` ({skipped} existing files preserved).",
                        choice.name
                    )
                };
                host::notify(NotificationLevel::Info, "Workspace", &msg);
                Ok(Some(choice.root))
            }
            Err(Error::Denied(msg)) if is_untrusted_project_error(&msg) => {
                host::notify(
                    NotificationLevel::Warning,
                    "Workspace: Project Trust Required",
                    "Trust the current project in OpenIDEA before initializing the AGENTS.md scaffold.",
                );
                Ok(None)
            }
            Err(Error::Denied(_)) => {
                let cap = if is_win {
                    "process:powershell"
                } else {
                    "process:sh"
                };
                notify_permission_required(
                    "Workspace: Permission Required",
                    &format!(
                        "Grant `{cap}` in Settings › Plugins › Workspace to initialize the AGENTS.md scaffold."
                    ),
                );
                Ok(None)
            }
            Err(e) => Err(Error::Failed(format!(
                "failed to initialize AGENTS.md scaffold: {e}"
            ))),
        }
    }

    fn cmd_sync_links(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let resolved = self.resolve_workspace(&project_root, &native, &settings);

        let Some(plan) = self.compute_projection(&resolved, &project_root, &native, &settings)
        else {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                "Isolated symlink projection is inactive (create/open a Workspace, add projects, or set Isolated terminal mode to `always`).",
            );
            return Ok(None);
        };

        let state = self.sync_projection(&project, &project_root, &plan, true, true);
        let key = path_key(&project_root);
        self.sync_states.insert(key.clone(), state.clone());
        let SyncState::Synced(dir) = state else {
            host::refresh_view(VIEW_ID);
            return Ok(None);
        };
        self.synced_fingerprints.insert(key, fingerprint(&plan));
        if self.selected_workspace.is_none()
            && should_sync_terminal_setting(&native)
            && !paths_equal(&dir, &project_root)
        {
            sync_container_terminal_setting(&project, &dir);
        }
        host::refresh_view(VIEW_ID);
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            &format!("Synced {} project link(s) in `{dir}`.", plan.links.len()),
        );
        Ok(Some(dir))
    }

    fn cmd_switch_named_workspace(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        if !native.is_container() {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                "Switch to Named Workspace applies to OpenIDEA Container Workspaces. Use `New Isolated Workspace…` to create one.",
            );
            return Ok(None);
        }
        let resolved = self.resolve_workspace(&project_root, &native, &settings);
        let Some(plan) = self.compute_projection(&resolved, &project_root, &native, &settings)
        else {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                "Add at least one project to this workspace first.",
            );
            return Ok(None);
        };
        let state = self.sync_projection(&project, &project_root, &plan, true, true);
        let key = path_key(&project_root);
        self.sync_states.insert(key.clone(), state.clone());
        let SyncState::Synced(dir) = state else {
            host::refresh_view(VIEW_ID);
            return Ok(None);
        };
        self.synced_fingerprints
            .insert(key.clone(), fingerprint(&plan));
        let name = workspace_root_label(&native, &project_root);
        if paths_equal(&dir, &project_root) {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                &format!("Already open in named workspace `{name}` (`{dir}`)."),
            );
            return Ok(Some(dir));
        }
        if self.selected_workspace.is_none() {
            sync_container_terminal_setting(&project, &dir);
        }
        self.switched_from.insert(key);
        host::open_project(&dir, false)?;
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            &format!("Opened named workspace `{name}` at `{dir}`."),
        );
        Ok(Some(dir))
    }

    fn compute_projection(
        &self,
        resolved: &Resolved,
        project_root: &str,
        native: &NativeMode,
        settings: &Settings,
    ) -> Option<ProjectionPlan> {
        let added = state::get_added_projects(&resolved.root);
        let mut member_paths: Vec<String> = Vec::new();
        match native {
            NativeMode::Container { members, .. } | NativeMode::Attached { members, .. } => {
                member_paths.extend(members.iter().cloned());
                for p in &added {
                    if !member_paths.iter().any(|m| paths_equal(m, p)) {
                        member_paths.push(p.clone());
                    }
                }
            }
            NativeMode::Single => {
                if !added.is_empty() {
                    member_paths.push(normalize_path(project_root).to_owned());
                    for p in &added {
                        if !member_paths.iter().any(|m| paths_equal(m, p)) {
                            member_paths.push(p.clone());
                        }
                    }
                } else if settings.isolated_mode == IsolatedMode::Always {
                    let (entries, _) =
                        self.load_workspace_projects(resolved, project_root, native, settings);
                    member_paths.extend(entries.into_iter().map(|e| e.path));
                }
            }
        }

        plan_projection(
            settings.isolated_mode,
            native,
            &resolved.root,
            &member_paths,
            !added.is_empty(),
            &settings.isolated_dir,
        )
    }

    fn cache_host_home_from_resolved_dir(&mut self, planned_dir: &str, resolved_dir: &str) {
        let planned = normalize_path(planned_dir);
        let Some(relative) = planned
            .strip_prefix("~/")
            .or_else(|| planned.strip_prefix("~\\"))
        else {
            if planned == "~" {
                self.host_home = Some(normalize_path(resolved_dir).to_owned());
            }
            return;
        };
        let relative = relative.replace('\\', "/");
        let resolved = normalize_path(resolved_dir).replace('\\', "/");
        let Some(home) = resolved.strip_suffix(&relative) else {
            return;
        };
        if !home.ends_with('/') {
            return;
        }
        let home = normalize_path(home).to_owned();
        if !home.is_empty() {
            self.host_home = Some(home);
        }
    }

    /// Runs the platform projection script (PowerShell junctions on Windows with Git Bash `sh`
    /// fallback; POSIX `sh` symlinks on macOS/Linux).
    fn sync_projection(
        &mut self,
        project: &Project,
        project_root: &str,
        plan: &ProjectionPlan,
        notify_if_denied: bool,
        notify_if_untrusted: bool,
    ) -> SyncState {
        let is_win = is_windows_host(project_root, plan);
        let run_result = if is_win {
            // Extend OpenIDEA's default 5s timeout to the 60s background budget so cold-starting
            // Windows PowerShell 5.1 under Defender/antivirus does not get killed mid-sync.
            let _task = host::begin_task("Workspace: Syncing links", false);
            let (ps_args, ps_stdin) = sync_powershell_command(plan);
            match project.run_process("powershell", &ps_args, Some(&ps_stdin)) {
                Ok(out) => Ok(out),
                Err(Error::Denied(msg)) if is_untrusted_project_error(&msg) => {
                    Err(Error::Denied(msg))
                }
                Err(Error::Denied(cap)) => {
                    let sh_args = sync_command_args(plan);
                    match project.run_process("sh", &sh_args, plan.workspace_json.as_deref()) {
                        Ok(out) => Ok(out),
                        Err(Error::Denied(msg)) if is_untrusted_project_error(&msg) => {
                            Err(Error::Denied(msg))
                        }
                        Err(_) => Err(Error::Denied(cap)),
                    }
                }
                Err(Error::NotFound(_)) => {
                    let sh_args = sync_command_args(plan);
                    project.run_process("sh", &sh_args, plan.workspace_json.as_deref())
                }
                Err(Error::Failed(msg)) if is_missing_path_pin_error(&msg) => {
                    let sh_args = sync_command_args(plan);
                    match project.run_process("sh", &sh_args, plan.workspace_json.as_deref()) {
                        Ok(out) => Ok(out),
                        Err(_) => Err(Error::Failed(msg)),
                    }
                }
                Err(e) => Err(e),
            }
        } else {
            let args = sync_command_args(plan);
            project.run_process("sh", &args, plan.workspace_json.as_deref())
        };

        match run_result {
            Ok(out) if out.status == Some(0) => {
                let printed = out.stdout.trim();
                let resolved_dir = if printed.is_empty() {
                    plan.dir.clone()
                } else {
                    normalize_path(printed).to_owned()
                };
                self.cache_host_home_from_resolved_dir(&plan.dir, &resolved_dir);
                SyncState::Synced(resolved_dir)
            }
            Ok(out) => {
                let msg = if !out.stderr.trim().is_empty() {
                    out.stderr.trim().to_owned()
                } else {
                    format!("process exited with {:?}", out.status)
                };
                if notify_if_denied {
                    host::notify(
                        NotificationLevel::Warning,
                        "Workspace: Link Sync Failed",
                        &format!(
                            "Could not sync isolated workspace links ({msg}); using physical root."
                        ),
                    );
                }
                SyncState::Failed(msg)
            }
            Err(Error::Denied(msg)) if is_untrusted_project_error(&msg) => {
                if notify_if_untrusted {
                    host::notify(
                        NotificationLevel::Info,
                        "Workspace: Project Trust Required",
                        "Trust this project in OpenIDEA so Workspace can sync isolated project links.",
                    );
                }
                SyncState::WaitingForTrust
            }
            Err(Error::Denied(_)) => {
                let cap = if is_win {
                    "process:powershell"
                } else {
                    "process:sh"
                };
                let link_kind = if is_win {
                    "directory junction"
                } else {
                    "symlink"
                };
                if notify_if_denied {
                    notify_permission_required(
                        "Workspace: Permission Required for Isolation",
                        &format!(
                            "Grant `{cap}` in Settings › Plugins › Workspace to open terminals in an isolated {link_kind} directory containing only this workspace's projects."
                        ),
                    );
                }
                SyncState::CapabilityDenied(cap.to_owned())
            }
            Err(e) => {
                let msg = e.to_string();
                if notify_if_denied {
                    host::notify(
                        NotificationLevel::Warning,
                        "Workspace: Link Sync Failed",
                        &format!("Could not run workspace link sync ({msg}); using physical root."),
                    );
                }
                SyncState::Failed(msg)
            }
        }
    }

    fn try_background_sync_links(&mut self, ctx: &Invocation) {
        let Ok(Some((project, project_root))) = self.try_active_project(ctx) else {
            return;
        };
        let _ = self.sync_project_workspace(&project, &project_root, false, true);
    }

    fn cmd_attach_all(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let resolved = self.resolve_workspace(&project_root, &native, &settings);
        // Ensure a newly opened workspace is synced as soon as its sidebar renders (cached O(1) afterwards).
        let _ = self.sync_project_workspace(&project, &project_root, false, false);
        let (entries, fs_denied) =
            self.load_workspace_projects(&resolved, &project_root, &native, &settings);

        let unmounted: Vec<&ProjectEntry> = entries.iter().filter(|e| !e.is_mounted).collect();
        if unmounted.is_empty() {
            let msg = if fs_denied {
                "Grant optional `fs.read:~/` to discover sibling projects, or use Add Project Folder… to attach a folder."
            } else {
                "All workspace projects are already mounted in the Project panel."
            };
            host::notify(NotificationLevel::Info, "Workspace", msg);
            return Ok(None);
        }

        let items: Vec<PickItem> = unmounted
            .iter()
            .map(|p| PickItem::new(&p.path, &p.name).description(&p.path))
            .collect();

        let title = format!(
            "Attach Projects to Project View — {}",
            workspace_root_label(&native, &resolved.root)
        );
        let Some(selected) = host::pick_many(&title, &items)? else {
            return Ok(None);
        };
        if selected.is_empty() {
            return Ok(None);
        }

        let mut attached = 0usize;
        for path in &selected {
            if !self.attach_folder_to_project_view(path)? {
                return Ok(None);
            }
            attached += 1;
        }

        host::refresh_view(VIEW_ID);
        self.try_background_sync_links(ctx);
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            &format!("Attached {attached} project(s) into the Project panel."),
        );
        Ok(Some(attached.to_string()))
    }

    fn cmd_open_native_workspace(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);

        if native.is_container() {
            self.execute_ide_action("workspace.manage", None, "open Manage Workspace")?;
            return Ok(Some(project_root));
        }

        let resolved = self.resolve_workspace(&project_root, &native, &settings);
        if has_container_workspace_at(&resolved.root) {
            host::open_project(&resolved.root, false)?;
            return Ok(Some(resolved.root));
        }

        let choices = vec![
            PickItem::new("new-isolated", "New Isolated Workspace… (Recommended)")
                .description(&format!(
                    "Create `{}/<name>` with symlinks so built-in Terminal opens cleanly with only its projects",
                    settings.isolated_dir
                )),
            PickItem::new("create", "Open Native New Workspace Dialog…")
                .description("Open OpenIDEA's built-in New Workspace dialog"),
            PickItem::new("attach", "Attach Workspace Projects to Current Project View…")
                .description("Stay in this window and mount sibling projects directly into the Project panel"),
        ];

        match host::pick("Integrate Workspace into Project View", &choices)? {
            Some(c) if c == "new-isolated" => self.cmd_create_workspace(ctx),
            Some(c) if c == "create" => {
                self.execute_ide_action("workspace.create", None, "open New Workspace")?;
                Ok(Some("workspace.create".into()))
            }
            Some(c) if c == "attach" => self.cmd_attach_all(ctx),
            _ => Ok(None),
        }
    }

    fn cmd_add_project(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let resolved = self.resolve_workspace(&project_root, &native, &settings);

        let Some(chosen) = host::pick_directory("Add Project to Workspace", Some(&resolved.root))?
        else {
            return Ok(None);
        };
        let norm = normalize_path(&chosen).to_owned();
        state::add_project(&resolved.root, &norm);

        let mut attached = false;
        if settings.auto_attach_added && !native.is_mounted(&norm, &project_root) {
            attached = self.attach_folder_to_project_view(&norm)?;
        }

        host::refresh_view(VIEW_ID);
        self.try_background_sync_links(ctx);
        let _ = host::reveal_view(VIEW_ID);
        let suffix = if attached {
            " and attached it to the Project panel"
        } else {
            ""
        };
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            &format!(
                "Added `{}` to workspace `{}`{suffix}.",
                basename(&norm),
                workspace_root_label(&native, &resolved.root)
            ),
        );
        Ok(Some(norm))
    }

    fn cmd_set_workspace_root(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let current = self.resolve_workspace(&project_root, &native, &settings);

        let Some(chosen) =
            host::pick_directory("Select Workspace Root Directory", Some(&current.root))?
        else {
            return Ok(None);
        };
        let norm = normalize_path(&chosen).to_owned();
        state::set_custom_root(&project_root, &norm);
        host::refresh_view(VIEW_ID);
        self.try_background_sync_links(ctx);
        let _ = host::reveal_view(VIEW_ID);
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            &format!("Workspace root set to `{norm}`."),
        );
        Ok(Some(norm))
    }

    fn cmd_reset_workspace(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let current = self.resolve_workspace(&project_root, &native, &settings);
        state::reset_workspace(&project_root, &current.root);
        host::refresh_view(VIEW_ID);
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            "Reset custom workspace root and restored hidden projects.",
        );
        Ok(None)
    }

    fn cmd_view_reveal_project(&self, arg: Option<&str>) -> Result<Option<String>, Error> {
        let Some(key) = arg else { return Ok(None) };
        let Some((_kind, path)) = parse_item_key(key) else {
            return Ok(None);
        };
        host::select_in_project_view(NATIVE_PROJECT_VIEW_ID, path, Some(true))?;
        Ok(Some(path.to_owned()))
    }

    fn cmd_view_attach_project(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let Some(key) = arg else { return Ok(None) };
        let Some((_kind, path)) = parse_item_key(key) else {
            return Ok(None);
        };
        if self.attach_folder_to_project_view(path)? {
            self.try_background_sync_links(ctx);
            return Ok(Some(path.to_owned()));
        }
        Ok(None)
    }

    fn cmd_view_detach_project(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let Some(key) = arg else { return Ok(None) };
        let Some((_kind, path)) = parse_item_key(key) else {
            return Ok(None);
        };
        let (project, project_root) = self.active_project(ctx)?;
        let native = read_native_mode(&project, &project_root);

        if !native.is_container() && paths_equal(path, &project_root) {
            host::notify(
                NotificationLevel::Info,
                "Workspace",
                "Cannot detach the primary project from its own window. Open the parent folder as a native Container Workspace to manage all projects equally.",
            );
            return Ok(None);
        }

        let settings = Settings::load();
        let resolved = self.resolve_workspace(&project_root, &native, &settings);
        let action = native.detach_action();
        if self.execute_ide_action(
            action,
            Some(path),
            "detach a project from the Project panel",
        )? {
            state::remove_added_project(&resolved.root, path);
            host::refresh_view(VIEW_ID);
            self.try_background_sync_links(ctx);
            return Ok(Some(path.to_owned()));
        }
        Ok(None)
    }

    fn cmd_view_open_project(
        &self,
        arg: Option<&str>,
        new_window: bool,
    ) -> Result<Option<String>, Error> {
        let Some(key) = arg else { return Ok(None) };
        let path = if key.starts_with("managed:") {
            parse_managed_item_key(key).map(|(_, path)| path)
        } else {
            parse_item_key(key).map(|(_, path)| path.to_owned())
        };
        let Some(path) = path else { return Ok(None) };
        host::open_project(&path, new_window)?;
        Ok(Some(path))
    }

    fn cmd_view_open_terminal(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let Some(key) = arg else { return Ok(None) };
        let Some((kind, path)) = parse_item_key(key) else {
            return Ok(None);
        };
        if kind == "root" {
            return self.cmd_open_terminal(ctx, Some(path));
        }
        if self.open_terminal_at(path)? {
            return Ok(Some(path.to_owned()));
        }
        Ok(None)
    }

    fn cmd_remove_project(
        &mut self,
        ctx: &Invocation,
        arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let Some(key) = arg else { return Ok(None) };
        let Some((kind, path)) = parse_item_key(key) else {
            return Ok(None);
        };
        if kind != "project" && kind != "added" {
            return Ok(None);
        }
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let resolved = self.resolve_workspace(&project_root, &native, &settings);

        let removed = state::remove_or_hide_project(&resolved.root, path, kind == "added");
        host::refresh_view(VIEW_ID);
        if removed {
            self.try_background_sync_links(ctx);
        }
        let verb = if removed { "Removed" } else { "Hidden" };
        host::notify(
            NotificationLevel::Info,
            "Workspace",
            &format!("{verb} `{}` from workspace view.", basename(path)),
        );
        Ok(Some(path.to_owned()))
    }

    fn cmd_switch_project(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let resolved = self.resolve_workspace(&project_root, &native, &settings);

        let (entries, fs_denied) =
            self.load_workspace_projects(&resolved, &project_root, &native, &settings);
        if entries.is_empty() {
            let msg = if fs_denied {
                "Grant optional `fs.read:~/` or add projects in the Workspace panel first."
            } else {
                "No projects found in this workspace."
            };
            host::notify(NotificationLevel::Info, "Workspace", msg);
            return Ok(None);
        }

        let items: Vec<PickItem> = entries
            .iter()
            .map(|p| {
                let mut desc = p.path.clone();
                if p.is_mounted {
                    desc = format!("(in Project) {desc}");
                }
                PickItem::new(&p.path, &p.name).description(&desc)
            })
            .collect();

        let title = format!(
            "Switch Project — {}",
            workspace_root_label(&native, &resolved.root)
        );
        if let Some(chosen) = host::pick(&title, &items)? {
            if native.is_mounted(&chosen, &project_root) && !settings.open_in_new_window {
                host::select_in_project_view(NATIVE_PROJECT_VIEW_ID, &chosen, Some(true))?;
            } else {
                host::open_project(&chosen, settings.open_in_new_window)?;
            }
            return Ok(Some(chosen));
        }
        Ok(None)
    }

    fn project_terminal_root_item(
        &mut self,
        project_root: &str,
        native: &NativeMode,
        resolved: &Resolved,
    ) -> PickItem {
        let settings = Settings::load();
        let choices = self
            .workspace_choices(project_root, native, &settings)
            .unwrap_or_default();
        let selected = self.reconcile_workspace_selection(project_root, native, &choices);
        if let Some(choice) = selected {
            PickItem::new(
                "__workspace_root__",
                &format!("{} (workspace root)", choice.name),
            )
            .description(&choice.root)
        } else {
            PickItem::new(
                "__workspace_root__",
                &format!(
                    "{} (workspace root)",
                    workspace_root_label(native, &resolved.root)
                ),
            )
            .description(&resolved.root)
        }
    }

    fn cmd_project_terminal(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let resolved = self.resolve_workspace(&project_root, &native, &settings);
        let root_item = self.project_terminal_root_item(&project_root, &native, &resolved);
        let (entries, _fs_denied) =
            self.load_workspace_projects(&resolved, &project_root, &native, &settings);

        let mut items = Vec::with_capacity(entries.len() + 1);
        items.push(root_item);
        for p in &entries {
            let label = if p.is_current {
                format!("{} (current)", p.name)
            } else {
                p.name.clone()
            };
            items.push(PickItem::new(&p.path, &label).description(&p.path));
        }

        if let Some(chosen) = host::pick("Open Terminal in Project", &items)? {
            if chosen == "__workspace_root__" {
                return self.cmd_open_terminal(ctx, None);
            }
            if self.open_terminal_at(&chosen)? {
                return Ok(Some(chosen));
            }
        }
        Ok(None)
    }

    /// Uses the same managed workspace selection as the sidebar for project-wide commands.
    /// Marker and parent-directory discovery remain the fallback when no managed workspace exists.
    fn command_workspace(
        &mut self,
        project_root: &str,
        native: &NativeMode,
        settings: &Settings,
    ) -> (Resolved, NativeMode) {
        let choices = self
            .workspace_choices(project_root, native, settings)
            .unwrap_or_default();
        if let Some(choice) = self.reconcile_workspace_selection(project_root, native, &choices) {
            return (
                Resolved {
                    root: choice.root,
                    source: Source::NativeContainer,
                },
                NativeMode::Container {
                    name: choice.name,
                    members: choice.members,
                },
            );
        }
        (
            self.resolve_workspace(project_root, native, settings),
            native.clone(),
        )
    }

    fn cmd_git_status(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let (resolved, native) = self.command_workspace(&project_root, &native, &settings);

        let (entries, fs_denied) =
            self.load_workspace_projects(&resolved, &project_root, &native, &settings);
        let repos: Vec<&ProjectEntry> = entries.iter().filter(|p| p.is_git || fs_denied).collect();
        if repos.is_empty() {
            host::notify(
                NotificationLevel::Info,
                "Workspace: Git Status",
                &format!("No Git repositories found under `{}`.", resolved.root),
            );
            return Ok(None);
        }

        host::notify(
            NotificationLevel::Info,
            "Workspace: Git Status",
            &format!(
                "Refreshing Git status for {} repositories under `{}`…",
                repos.len(),
                resolved.root
            ),
        );
        let task = host::begin_task("Workspace: Git Status", true);
        let total = repos.len() as u32;
        let mut rows = Vec::with_capacity(repos.len());

        for (i, repo) in repos.iter().enumerate() {
            if task.is_cancelled() {
                break;
            }
            task.report(
                (i + 1) as u32,
                Some(total),
                Some(&format!(
                    "Refreshing Git status: {} ({}/{total})",
                    repo.name,
                    i + 1
                )),
            );
            match project.run_process("git", &status_args(&repo.path), None) {
                Ok(out) if out.status == Some(0) => {
                    let parsed = parse_status(&out.stdout);
                    let inline = format!("{} · {}", parsed.branch, parsed.changes_label());
                    self.git_summaries.insert(path_key(&repo.path), inline);
                    rows.push((repo.name.clone(), Ok(parsed)));
                }
                Ok(out) => {
                    let msg = if !out.stderr.trim().is_empty() {
                        out.stderr
                    } else {
                        format!("git exited with {:?}", out.status)
                    };
                    rows.push((repo.name.clone(), Err(msg)));
                }
                Err(Error::Denied(_)) => {
                    host::notify(
                        NotificationLevel::Warning,
                        "Workspace: Git Permission Required",
                        "Grant optional `process:git` in Settings › Plugins › Workspace to run batch Git commands.",
                    );
                    return Ok(None);
                }
                Err(e) => {
                    rows.push((repo.name.clone(), Err(e.to_string())));
                }
            }
        }
        let dirty = rows
            .iter()
            .filter(|(_, r)| matches!(r, Ok(s) if !s.is_clean()))
            .count();
        let errors = rows.iter().filter(|(_, r)| r.is_err()).count();
        let cancelled = rows.len() < repos.len();
        let task_status = if cancelled {
            "Git status refresh cancelled"
        } else if errors > 0 {
            "Git status refresh failed"
        } else {
            "Git status refreshed"
        };
        task.report(rows.len() as u32, Some(total), Some(task_status));
        host::refresh_view(VIEW_ID);

        let report = format_status_table(&resolved.root, &rows);
        write_output(&report)?;

        let (level, message) = if cancelled {
            (
                NotificationLevel::Warning,
                format!(
                    "Git status refresh cancelled: {} of {} repositories checked. Partial results are in Output › Workspace.",
                    rows.len(),
                    repos.len()
                ),
            )
        } else if errors > 0 {
            (
                NotificationLevel::Warning,
                format!(
                    "Git status refresh failed for {errors} of {} repositories. See Output › Workspace for details.",
                    repos.len()
                ),
            )
        } else {
            (
                NotificationLevel::Info,
                format!(
                    "Git status refreshed: {} repositories checked, {dirty} with local changes. See Output › Workspace.",
                    rows.len()
                ),
            )
        };
        host::notify(level, "Workspace: Git Status", &message);
        Ok(Some(report))
    }

    fn cmd_git_pull(&mut self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let (resolved, native) = self.command_workspace(&project_root, &native, &settings);

        let (entries, fs_denied) =
            self.load_workspace_projects(&resolved, &project_root, &native, &settings);
        let repos: Vec<&ProjectEntry> = entries.iter().filter(|p| p.is_git || fs_denied).collect();
        if repos.is_empty() {
            host::notify(
                NotificationLevel::Info,
                "Workspace: Git Pull",
                &format!("No Git repositories found under `{}`.", resolved.root),
            );
            return Ok(None);
        }

        let confirmed = host::confirm(
            "Workspace: Git Pull",
            &format!(
                "Run `git pull --ff-only` in {} repositories under `{}`?",
                repos.len(),
                resolved.root
            ),
        )?;
        if !confirmed {
            return Ok(None);
        }

        host::notify(
            NotificationLevel::Info,
            "Workspace: Git Pull",
            &format!(
                "Pulling latest changes for {} repositories under `{}`…",
                repos.len(),
                resolved.root
            ),
        );
        let task = host::begin_task("Workspace: Git Pull", true);
        let total = repos.len() as u32;
        let mut rows = Vec::with_capacity(repos.len());

        for (i, repo) in repos.iter().enumerate() {
            if task.is_cancelled() {
                break;
            }
            task.report(
                (i + 1) as u32,
                Some(total),
                Some(&format!(
                    "Pulling latest changes: {} ({}/{total})",
                    repo.name,
                    i + 1
                )),
            );
            match project.run_process("git", &pull_args(&repo.path), None) {
                Ok(out) => {
                    rows.push((
                        repo.name.clone(),
                        PullOutcome::from_output(out.status, &out.stdout, &out.stderr),
                    ));
                }
                Err(Error::Denied(_)) => {
                    host::notify(
                        NotificationLevel::Warning,
                        "Workspace: Git Permission Required",
                        "Grant optional `process:git` in Settings › Plugins › Workspace to run batch Git commands.",
                    );
                    return Ok(None);
                }
                Err(e) => {
                    rows.push((repo.name.clone(), PullOutcome::Failed(e.to_string())));
                }
            }
        }
        let updated = rows
            .iter()
            .filter(|(_, o)| matches!(o, PullOutcome::Updated(_)))
            .count();
        let up_to_date = rows
            .iter()
            .filter(|(_, o)| matches!(o, PullOutcome::UpToDate))
            .count();
        let failed = rows
            .iter()
            .filter(|(_, o)| matches!(o, PullOutcome::Failed(_)))
            .count();
        let cancelled = rows.len() < repos.len();
        let task_status = if cancelled {
            "Git pull cancelled"
        } else if failed > 0 {
            "Git pull failed"
        } else if updated == 0 {
            "All repositories up to date"
        } else {
            "Git pull completed"
        };
        task.report(rows.len() as u32, Some(total), Some(task_status));

        let report = format_pull_report(&resolved.root, &rows);
        write_output(&report)?;

        let (level, message) = if cancelled {
            (
                NotificationLevel::Warning,
                format!(
                    "Git pull cancelled: {} of {} repositories processed. See Output › Workspace for partial results.",
                    rows.len(),
                    repos.len()
                ),
            )
        } else if failed > 0 {
            (
                NotificationLevel::Warning,
                format!(
                    "Git pull failed for {failed} of {} repositories: {updated} updated, {up_to_date} already up to date. See Output › Workspace for details.",
                    repos.len()
                ),
            )
        } else if updated == 0 {
            (
                NotificationLevel::Info,
                format!("All {} repositories are already up to date.", rows.len()),
            )
        } else {
            (
                NotificationLevel::Info,
                format!(
                    "Git pull completed: {updated} updated, {up_to_date} already up to date. See Output › Workspace."
                ),
            )
        };
        host::notify(level, "Workspace: Git Pull", &message);
        Ok(Some(report))
    }

    fn cmd_show_info(&self, ctx: &Invocation) -> Result<Option<String>, Error> {
        let (project, project_root) = self.active_project(ctx)?;
        let settings = Settings::load();
        let native = read_native_mode(&project, &project_root);
        let resolved = self.resolve_workspace(&project_root, &native, &settings);

        let mode_str = match &native {
            NativeMode::Container { name, members } => {
                format!(
                    "Native Container Workspace `{name}` ({} members)",
                    members.len()
                )
            }
            NativeMode::Attached { members, .. } => {
                format!(
                    "Primary project with {} attached root(s)",
                    members.len().saturating_sub(1)
                )
            }
            NativeMode::Single => "Single project".to_owned(),
        };

        let projection_info =
            match self.compute_projection(&resolved, &project_root, &native, &settings) {
                Some(plan) => {
                    let backend = if is_windows_host(&project_root, &plan) {
                        "Windows junctions"
                    } else {
                        "symlinks"
                    };
                    format!("{} ({} {backend})", plan.dir, plan.links.len())
                }
                None => format!("{} (direct physical root)", resolved.root),
            };

        let sync_status_str = match self.sync_states.get(&path_key(&project_root)) {
            Some(SyncState::Synced(dir)) => format!("synced ({dir})"),
            Some(SyncState::WaitingForTrust) => "waiting for Project Trust".to_owned(),
            Some(SyncState::CapabilityDenied(cap)) => {
                format!("permission required: grant `{cap}` in Settings › Plugins › Workspace")
            }
            Some(SyncState::Failed(err)) => format!("failed ({err})"),
            None => "not synced yet (run Workspace: Sync Isolated Workspace Links)".to_owned(),
        };

        let mut out = format!(
            "=== Workspace Info ===\n\
             Workspace name : {}\n\
             Workspace root : {}\n\
             Resolution     : {} (marker: {})\n\
             Native mode    : {}\n\
             Terminal dir   : {}\n\
             Link sync      : {}\n\
             Active project : {}\n\n",
            workspace_root_label(&native, &resolved.root),
            resolved.root,
            resolved.source.label(),
            settings.marker,
            mode_str,
            projection_info,
            sync_status_str,
            project_root
        );

        let (entries, fs_denied) =
            self.load_workspace_projects(&resolved, &project_root, &native, &settings);
        if fs_denied {
            out.push_str(
                "Note: `fs.read:~/` is not granted — showing only active, mounted, and manually added projects.\n\n",
            );
        }

        if entries.is_empty() {
            out.push_str("Projects: (none detected)\n");
        } else {
            out.push_str(&format!("Projects ({}):\n", entries.len()));
            let name_w = entries.iter().map(|p| p.name.len()).max().unwrap_or(4);
            for p in &entries {
                let mark = if p.is_current {
                    "*"
                } else if p.is_mounted {
                    "+"
                } else {
                    " "
                };
                let mut tags = p.markers.clone();
                if p.is_mounted {
                    tags.push("in Project".into());
                } else if p.is_added {
                    tags.push("added".into());
                }
                let tag_str = if tags.is_empty() {
                    String::from("-")
                } else {
                    tags.join(", ")
                };
                out.push_str(&format!(
                    " {mark} {:<name_w$}  [{}]  {}\n",
                    p.name, tag_str, p.path
                ));
            }
        }

        write_output(&out)?;
        let _ = host::output_reveal(OUTPUT_CHANNEL);
        Ok(Some(out))
    }
}

fn sync_container_terminal_setting(project: &Project, dir: &str) {
    let existing = project.read_file(SETTINGS_FILE).unwrap_or_default();
    if let Some(updated) = upsert_terminal_start_directory(&existing, dir) {
        let _ = project.write_file(SETTINGS_FILE, &updated);
    }
}

fn maybe_clear_managed_terminal_setting(project: &Project, isolated_base_dir: &str) {
    let Ok(existing) = project.read_file(SETTINGS_FILE) else {
        return;
    };
    let Some(current_dir) = read_terminal_start_directory(&existing) else {
        return;
    };
    if is_managed_isolated_dir(&current_dir, isolated_base_dir)
        && let Some(updated) = remove_terminal_start_directory(&existing)
    {
        let _ = project.write_file(SETTINGS_FILE, &updated);
    }
}

fn write_output(text: &str) -> Result<(), Error> {
    host::output_clear(OUTPUT_CHANNEL)?;
    host::output_append(OUTPUT_CHANNEL, text)
}

register_plugin!(WorkspacePlugin, views);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::ProcessOutput;
    use openidea_plugin::mock::MockHost;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn setup_workspace_host() -> MockHost {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:git",
            "storage",
        ]);
        host.set_project_root(Some("/Users/alice/projects/app-a"));
        host.add_external_file("/Users/alice/projects/.openidea-workspace", "");
        host.add_external_file("/Users/alice/projects/app-a/Cargo.toml", "[package]");
        host.add_external_file(
            "/Users/alice/projects/app-a/.git/HEAD",
            "ref: refs/heads/main",
        );
        host.add_external_file("/Users/alice/projects/app-b/package.json", "{}");
        host.add_external_file(
            "/Users/alice/projects/app-b/.git/HEAD",
            "ref: refs/heads/main",
        );
        host.add_external_file("/Users/alice/projects/scratch/notes.txt", "hello");
        host
    }

    fn view_html(view: &View) -> &str {
        match &view.body {
            Body::Html(html) => html,
            _ => panic!("expected HTML body"),
        }
    }

    #[test]
    fn open_workspace_reveals_sidebar_view() {
        let host = setup_workspace_host();
        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("open-workspace", &host.invocation(), None)
            .unwrap();
        assert_eq!(host.revealed_views(), vec![VIEW_ID]);
        assert_eq!(host.refreshed_views(), vec![VIEW_ID]);
    }

    #[test]
    fn view_renders_mounted_and_unmounted_projects() {
        let host = setup_managed_workspace_host();
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            r#"{"version":1,"name":"team","projects":["/Users/alice/projects/app-a","/Users/alice/projects/app-b"]}"#,
        );
        let mut plugin = WorkspacePlugin::default();
        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();

        assert_eq!(view.toolbar.len(), 2);
        assert_eq!(view.toolbar[0].id, "git-status");
        assert_eq!(view.toolbar[0].label, "Refresh Status");
        assert_eq!(view.toolbar[0].icon.as_deref(), Some("refresh"));
        assert_eq!(view.toolbar[1].id, "git-pull");
        assert_eq!(view.toolbar[1].label, "Pull Latest Changes");
        assert_eq!(view.status.as_deref(), Some("1 workspace · 2 projects"));

        let html = view_html(&view);
        assert!(html.contains("root:/Users/alice/workspaces/team"));
        assert!(html.contains("2 projects"));
        assert!(html.contains(">app-a</span>"));
        assert!(html.contains(">app-b</span>"));
        assert_eq!(html.matches("class=\"workspace-row selected\"").count(), 1);
        assert_eq!(html.matches("aria-current=\"true\"").count(), 0);
        assert_eq!(html.matches(">Current</span>").count(), 0);
        assert!(!html.contains(">In Project</span>"));

        // Collapsing root hides children and marks root expanded = false; expanding restores them.
        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Collapse("root:/Users/alice/workspaces/team".into()),
                &host.invocation(),
            )
            .unwrap();
        let collapsed_view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let collapsed_html = view_html(&collapsed_view);
        assert!(collapsed_html.contains("aria-expanded=\"false\""));
        assert!(!collapsed_html.contains("class=\"project-row\""));

        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Expand("root:/Users/alice/workspaces/team".into()),
                &host.invocation(),
            )
            .unwrap();
        let expanded_view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let expanded_html = view_html(&expanded_view);
        assert!(expanded_html.contains("aria-expanded=\"true\""));
        assert_eq!(expanded_html.matches("class=\"project-row\"").count(), 2);
    }

    #[test]
    fn current_non_workspace_directory_is_not_listed() {
        let host = setup_workspace_host();
        let mut plugin = WorkspacePlugin::default();

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);

        assert!(!html.contains("current-root:"));
        assert!(!html.contains("class=\"workspace-row\""));
        assert_eq!(view.status.as_deref(), Some("0 workspaces · 0 projects"));
    }

    #[test]
    fn view_lists_all_managed_workspaces_and_their_projects() {
        let host = setup_managed_workspace_host();
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        let mut plugin = WorkspacePlugin::default();

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert_eq!(view.status.as_deref(), Some("2 workspaces · 2 projects"));
        let html = view_html(&view);
        assert!(html.find(">team</span>").unwrap() < html.find(">team-two</span>").unwrap());
        assert!(html.contains("root:/Users/alice/workspaces/team"));
        assert!(html.contains("root:/Users/alice/workspaces/team-two"));
        assert!(html.contains("1 project"));
        let managed_key = workspace_item_key(
            "managed",
            "/Users/alice/workspaces/team",
            "/Users/alice/projects/app-a",
        );
        assert!(html.contains(&workspace_html::escape(&managed_key)));
    }

    #[test]
    fn selected_workspace_render_does_not_mark_unopened_workspace_current() {
        let host = setup_managed_workspace_host();
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        let mut plugin = WorkspacePlugin::default();

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);

        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        assert_eq!(html.matches("class=\"workspace-row selected\"").count(), 1);
        assert_eq!(html.matches("aria-current=\"true\"").count(), 0);
        assert_eq!(html.matches(">Current</span>").count(), 0);
        assert!(html.contains(
            "class=\"workspace-row selected\" data-key=\"root:/Users/alice/workspaces/team\""
        ));
        assert!(html.contains(
            "class=\"workspace-row\" data-key=\"root:/Users/alice/workspaces/team-two\""
        ));
    }

    #[test]
    fn workspace_choices_deduplicates_tilde_and_absolute_current_root() {
        let env_home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap();
        let env_read = format!("fs.read:{env_home}");
        let host = setup_managed_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "fs.read:/Users/alice",
            &env_read,
            "process:git",
            "process:sh",
            "storage",
        ]);
        host.set_setting("isolatedWorkspaceDir", r#""~/.openidea/workspaces""#);
        host.set_project_root(Some("/Users/alice/.openidea/workspaces/plugins"));
        let manifest = r#"{"version":1,"name":"plugins","projects":[]}"#;
        host.add_file(WORKSPACE_FILE, manifest);
        host.add_external_file(
            "/Users/alice/.openidea/workspaces/plugins/.openidea/workspace.json",
            manifest,
        );
        host.add_external_file(
            &format!("{env_home}/.openidea/workspaces/plugins/.openidea/workspace.json"),
            manifest,
        );
        host.on_process("sh", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/.openidea/workspaces/plugins\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();
        plugin.cache_host_home_from_resolved_dir(
            "~/.openidea/workspaces/plugins",
            "/Users/alice/.openidea/workspaces/plugins",
        );

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);

        assert_eq!(html.matches(">plugins</span>").count(), 1);
        assert!(html.contains(
            "data-key=\"root:/Users/alice/.openidea/workspaces/plugins\""
        ));
    }

    #[test]
    fn home_relative_path_matches_absolute_suffix_without_environment_home() {
        assert!(home_relative_matches_absolute(
            "~/.openidea/workspaces/plugins",
            "/host/without/env/.openidea/workspaces/plugins"
        ));
        assert!(home_relative_matches_absolute(
            r"~\.openidea\workspaces\plugins",
            "/host/without/env/.openidea/workspaces/plugins"
        ));
        assert!(!home_relative_matches_absolute(
            "~/.openidea/workspaces/plugins",
            "/host/without/env/other/plugins"
        ));
        assert!(!home_relative_matches_absolute("~", "/host/without/env"));
    }

    #[test]
    fn windows_workspace_paths_use_resolved_home_and_preserve_drive_identity() {
        let mut plugin = WorkspacePlugin::default();
        plugin.host_home = Some(r"C:\Users\Alice".into());

        assert!(plugin.same_host_path(
            r"~\.openidea\workspaces\Team",
            r"c:\users\alice\.openidea\workspaces\team"
        ));
        assert!(plugin.same_host_path(
            "~/.openidea/workspaces/Team",
            r"C:\Users\Alice\.openidea\workspaces\team"
        ));
        assert!(!plugin.same_host_path(
            r"~\.openidea\workspaces\Team",
            r"D:\Users\Alice\.openidea\workspaces\team"
        ));
    }

    #[test]
    fn tilde_current_workspace_deduplicates_before_host_home_sync() {
        let env_home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap();
        let env_read = format!("fs.read:{env_home}");
        let host = setup_managed_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "fs.read:/Users/alice",
            &env_read,
            "process:sh",
            "storage",
        ]);
        host.set_setting("isolatedWorkspaceDir", r#""~/.openidea/workspaces""#);
        host.set_project_root(Some("~/.openidea/workspaces/plugins"));
        let manifest = r#"{"version":1,"name":"plugins","projects":[]}"#;
        host.add_file(WORKSPACE_FILE, manifest);
        host.add_external_file(
            &format!("{env_home}/.openidea/workspaces/plugins/.openidea/workspace.json"),
            manifest,
        );
        let process_home = env_home.clone();
        host.on_process("sh", move |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{process_home}/.openidea/workspaces/plugins\n"),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);

        assert_eq!(html.matches(">plugins</span>").count(), 1);
        assert_eq!(html.matches(">Current</span>").count(), 1);
        let selected = plugin.selected_workspace.as_deref().unwrap();
        assert!(paths_equal(
            selected,
            &format!("{env_home}/.openidea/workspaces/plugins")
        ));
    }

    #[test]
    fn selected_workspace_render_prefers_active_container() {
        let host = setup_managed_workspace_host();
        host.set_project_root(Some("/Users/alice/workspaces/team-two"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        let process_count = Rc::new(RefCell::new(0));
        let process_ref = Rc::clone(&process_count);
        host.on_process("sh", move |_, _| {
            *process_ref.borrow_mut() += 1;
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team-two\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);

        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team-two")
        );
        assert!(html.contains(
            "class=\"workspace-row selected\" data-key=\"root:/Users/alice/workspaces/team-two\""
        ));
        assert!(
            html.contains("class=\"workspace-row\" data-key=\"root:/Users/alice/workspaces/team\"")
        );
        assert_eq!(*process_count.borrow(), 1);

        plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert_eq!(*process_count.borrow(), 1);
    }

    #[test]
    fn noncurrent_workspace_render_does_not_sync_or_write_terminal_setting() {
        let host = setup_managed_workspace_host();
        host.add_file(
            SETTINGS_FILE,
            "[terminal]\nstartDirectory = \"/Users/alice/projects/app-a\"\n",
        );
        let process_count = Rc::new(RefCell::new(0));
        let process_ref = Rc::clone(&process_count);
        host.on_process("sh", move |_, _| {
            *process_ref.borrow_mut() += 1;
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        plugin.render(VIEW_ID, None, &host.invocation()).unwrap();

        assert_eq!(*process_count.borrow(), 0);
        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(
            read_terminal_start_directory(&settings).as_deref(),
            Some("/Users/alice/projects/app-a")
        );
    }

    #[test]
    fn container_workspace_stays_at_project_root_and_marks_members_mounted() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "ide.commands",
            "fs.read:/Users/alice",
            "storage",
        ]);
        host.set_project_root(Some("/Users/alice/projects"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"MyProjects","projects":["/Users/alice/projects/app-a","/Users/alice/projects/app-b"]}"#,
        );
        host.add_external_file("/Users/alice/projects/app-a/Cargo.toml", "");
        host.add_external_file("/Users/alice/projects/app-b/go.mod", "");

        let mut plugin = WorkspacePlugin::default();
        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);
        assert!(html.contains("root:/Users/alice/projects"));
        assert!(html.contains(">MyProjects</span>"));
        assert!(html.contains("2 projects"));
        for path in ["/Users/alice/projects/app-a", "/Users/alice/projects/app-b"] {
            let key = workspace_item_key("managed", "/Users/alice/projects", path);
            assert!(html.contains(&workspace_html::escape(&key)));
        }

        let status = host.status_items();
        let item = status.get(STATUS_ITEM_ID).expect("dynamic status bar item");
        assert_eq!(item.text, "Workspace: MyProjects (2)");
    }

    #[test]
    fn add_project_auto_attaches_to_project_view() {
        let host = setup_workspace_host();
        host.add_external_file("/Users/alice/other/extra-lib/go.mod", "module extra");
        host.answer_next_prompt(Some(&["/Users/alice/other/extra-lib"]));

        let attached: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let attached_ref = Rc::clone(&attached);
        host.on_command("project.attachFolder", move |arg| {
            attached_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });

        let mut plugin = WorkspacePlugin::default();
        let added = plugin
            .run_command("add-project", &host.invocation(), None)
            .unwrap();
        assert_eq!(added.as_deref(), Some("/Users/alice/other/extra-lib"));
        assert_eq!(
            *attached.borrow(),
            vec![Some("/Users/alice/other/extra-lib".into())]
        );
    }

    #[test]
    fn attach_all_mounts_selected_siblings() {
        let host = setup_workspace_host();
        host.answer_next_prompt(Some(&["/Users/alice/projects/app-b"]));

        let attached: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let attached_ref = Rc::clone(&attached);
        host.on_command("project.attachFolder", move |arg| {
            attached_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });

        let mut plugin = WorkspacePlugin::default();
        let count = plugin
            .run_command("attach-all", &host.invocation(), None)
            .unwrap();
        assert_eq!(count.as_deref(), Some("1"));
        assert_eq!(
            *attached.borrow(),
            vec![Some("/Users/alice/projects/app-b".into())]
        );
    }

    #[test]
    fn detach_project_dispatches_right_action_for_attached_and_container_modes() {
        // Attached mode -> project.detach
        {
            let host = setup_workspace_host();
            host.add_file(
                WORKSPACE_FILE,
                r#"{"version":1,"name":"app-a","projects":["/Users/alice/projects/app-a","/Users/alice/projects/app-b"]}"#,
            );
            let detached: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
            let dref = Rc::clone(&detached);
            host.on_command("project.detach", move |arg| {
                dref.borrow_mut().push(arg.map(str::to_owned));
                Ok(None)
            });

            let mut plugin = WorkspacePlugin::default();
            plugin
                .run_command(
                    "view-detach-project",
                    &host.invocation(),
                    Some("mounted:/Users/alice/projects/app-b"),
                )
                .unwrap();
            assert_eq!(
                *detached.borrow(),
                vec![Some("/Users/alice/projects/app-b".into())]
            );
        }

        // Container mode -> workspace.removeProject
        {
            let host =
                MockHost::install().with_capabilities(&["project.read", "ide.commands", "storage"]);
            host.set_project_root(Some("/Users/alice/projects"));
            host.add_file(
                WORKSPACE_FILE,
                r#"{"version":1,"name":"projects","projects":["/Users/alice/projects/app-a"]}"#,
            );
            let removed: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
            let rref = Rc::clone(&removed);
            host.on_command("workspace.removeProject", move |arg| {
                rref.borrow_mut().push(arg.map(str::to_owned));
                Ok(None)
            });

            let mut plugin = WorkspacePlugin::default();
            plugin
                .run_command(
                    "view-detach-project",
                    &host.invocation(),
                    Some("mounted:/Users/alice/projects/app-a"),
                )
                .unwrap();
            assert_eq!(
                *removed.borrow(),
                vec![Some("/Users/alice/projects/app-a".into())]
            );
        }
    }

    #[test]
    fn open_native_workspace_handles_existing_container_and_create_flow() {
        // When parent already has container workspace.json -> opens it directly
        {
            let host = setup_workspace_host();
            host.add_external_file(
                "/Users/alice/projects/.openidea/workspace.json",
                r#"{"version":1,"name":"projects","projects":["/Users/alice/projects/app-a"]}"#,
            );
            let mut plugin = WorkspacePlugin::default();
            let res = plugin
                .run_command("open-native-workspace", &host.invocation(), None)
                .unwrap();
            assert_eq!(res.as_deref(), Some("/Users/alice/projects"));
            assert_eq!(
                host.opened_projects(),
                vec![("/Users/alice/projects".into(), false)]
            );
        }

        // When no container exists -> picker chooses "create" -> runs workspace.create
        {
            let host = setup_workspace_host();
            host.answer_next_prompt(Some(&["create"]));
            let created = Rc::new(RefCell::new(false));
            let cref = Rc::clone(&created);
            host.on_command("workspace.create", move |_| {
                *cref.borrow_mut() = true;
                Ok(None)
            });

            let mut plugin = WorkspacePlugin::default();
            plugin
                .run_command("open-native-workspace", &host.invocation(), None)
                .unwrap();
            assert!(*created.borrow());
        }

        // When already inside container workspace -> runs workspace.manage
        {
            let host =
                MockHost::install().with_capabilities(&["project.read", "ide.commands", "storage"]);
            host.set_project_root(Some("/Users/alice/projects"));
            host.add_file(
                WORKSPACE_FILE,
                r#"{"version":1,"name":"projects","projects":["/Users/alice/projects/app-a"]}"#,
            );
            let managed = Rc::new(RefCell::new(false));
            let mref = Rc::clone(&managed);
            host.on_command("workspace.manage", move |_| {
                *mref.borrow_mut() = true;
                Ok(None)
            });

            let mut plugin = WorkspacePlugin::default();
            plugin
                .run_command("open-native-workspace", &host.invocation(), None)
                .unwrap();
            assert!(*managed.borrow());
        }
    }

    #[test]
    fn open_terminal_invokes_terminal_open_at_workspace_root() {
        let host = setup_workspace_host();
        let called: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let called_ref = Rc::clone(&called);
        host.on_command("terminal.openAt", move |arg| {
            called_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });

        let mut plugin = WorkspacePlugin::default();
        let out = plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap();

        assert_eq!(out.as_deref(), Some("/Users/alice/projects"));
        assert_eq!(*called.borrow(), vec![Some("/Users/alice/projects".into())]);
        assert!(host.notifications().is_empty());
    }

    #[test]
    fn open_terminal_fallback_notifies_only_once() {
        let host =
            MockHost::install().with_capabilities(&["project.read", "ide.commands", "storage"]);
        host.set_project_root(Some("/Users/alice/projects/app-a"));
        host.on_command("terminal.openAt", |_| Ok(None));

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap();
        plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap();

        assert_eq!(host.notifications().len(), 1);
        assert!(host.notifications()[0].body.contains(".openidea-workspace"));
        assert_eq!(
            host.storage().get(FALLBACK_HINT_KEY).map(String::as_str),
            Some("1")
        );
    }

    #[test]
    fn open_terminal_degrades_gracefully_without_ide_commands() {
        let host = MockHost::install().with_capabilities(&["project.read", "storage"]);
        host.set_project_root(Some("/Users/alice/projects/app-a"));

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap();

        assert_eq!(host.notifications().len(), 1);
        assert!(host.notifications()[0].body.contains("ide.commands"));
    }

    #[test]
    fn selected_workspace_open_terminal_routes_all_root_entries() {
        let host = setup_managed_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        host.on_process("sh", |args, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{}\n", args[4]),
                stderr: String::new(),
            })
        });
        let opened: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let opened_ref = Rc::clone(&opened);
        host.on_command("terminal.openAt", move |arg| {
            opened_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });
        let mut plugin = WorkspacePlugin::default();
        plugin
            .select_workspace_root(
                &host.invocation(),
                "/Users/alice/workspaces/team-two",
            )
            .unwrap();

        let opened_root = plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap();
        assert_eq!(
            opened_root.as_deref(),
            Some("/Users/alice/workspaces/team-two")
        );
        assert_eq!(
            opened.borrow().last(),
            Some(&Some("/Users/alice/workspaces/team-two".into()))
        );
        assert_eq!(
            host.invocation().project().unwrap().root().unwrap(),
            "/Users/alice/projects/app-a"
        );
        assert!(host.opened_projects().is_empty());

        let refresh_count = host.refreshed_views().len();
        let opened_root = plugin
            .run_command(
                "view-open-terminal",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/team"),
            )
            .unwrap();
        assert_eq!(opened_root.as_deref(), Some("/Users/alice/workspaces/team"));
        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        assert_eq!(&host.refreshed_views()[refresh_count..], &[VIEW_ID]);
        assert_eq!(
            opened.borrow().last(),
            Some(&Some("/Users/alice/workspaces/team".into()))
        );

        let terminal_count = opened.borrow().len();
        let refresh_count = host.refreshed_views().len();
        let invalid = plugin
            .run_command(
                "view-open-terminal",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/missing"),
            )
            .unwrap();
        assert_eq!(invalid, None);
        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        assert_eq!(opened.borrow().len(), terminal_count);
        assert_eq!(host.refreshed_views().len(), refresh_count);
        assert!(host.opened_projects().is_empty());
    }

    #[test]
    fn selected_workspace_project_terminal_uses_selected_root_item() {
        let host = setup_managed_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        host.on_process("sh", |args, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{}\n", args[4]),
                stderr: String::new(),
            })
        });
        let opened: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let opened_ref = Rc::clone(&opened);
        host.on_command("terminal.openAt", move |arg| {
            opened_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });
        let mut plugin = WorkspacePlugin::default();
        plugin
            .select_workspace_root(
                &host.invocation(),
                "/Users/alice/workspaces/team-two",
            )
            .unwrap();
        let project = host.invocation().project().unwrap();
        let project_root = project.root().unwrap();
        let native = read_native_mode(&project, &project_root);
        let resolved = plugin.resolve_workspace(&project_root, &native, &Settings::load());

        let item = plugin.project_terminal_root_item(&project_root, &native, &resolved);
        assert_eq!(item.key, "__workspace_root__");
        assert_eq!(item.label, "team-two (workspace root)");
        assert_eq!(
            item.description.as_deref(),
            Some("/Users/alice/workspaces/team-two")
        );

        host.answer_next_prompt(Some(&["__workspace_root__"]));
        let opened_root = plugin
            .run_command("project-terminal", &host.invocation(), None)
            .unwrap();
        assert_eq!(
            opened_root.as_deref(),
            Some("/Users/alice/workspaces/team-two")
        );
        assert_eq!(
            *opened.borrow(),
            vec![Some("/Users/alice/workspaces/team-two".into())]
        );
        assert!(host.opened_projects().is_empty());
    }

    #[test]
    fn selected_workspace_empty_workspace_syncs_zero_links_and_opens_root() {
        let host = setup_managed_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            r#"{"version":1,"name":"team","projects":[]}"#,
        );
        let process_args: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let process_ref = Rc::clone(&process_args);
        host.on_process("sh", move |args, _| {
            process_ref.borrow_mut().push(args.to_vec());
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let opened: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let opened_ref = Rc::clone(&opened);
        host.on_command("terminal.openAt", move |arg| {
            opened_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });
        let mut plugin = WorkspacePlugin::default();

        let opened_root = plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap();

        assert_eq!(opened_root.as_deref(), Some("/Users/alice/workspaces/team"));
        assert_eq!(
            *opened.borrow(),
            vec![Some("/Users/alice/workspaces/team".into())]
        );
        let calls = process_args.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].len(), 5);
        assert_eq!(calls[0][3], "");
        assert_eq!(calls[0][4], "/Users/alice/workspaces/team");
        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(
            read_terminal_start_directory(&settings).as_deref(),
            Some("/Users/alice/workspaces/team")
        );
    }

    #[test]
    fn selected_workspace_windows_noncurrent_uses_direct_projection() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:C:/Users/alice",
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some("C:/Users/alice/projects/app-a"));
        host.set_setting("isolatedWorkspaceDir", r#""C:/Users/alice/workspaces""#);
        host.add_external_file(
            "C:/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["D:/repos/app-b"]}"#,
        );
        let powershell_stdin: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let stdin_ref = Rc::clone(&powershell_stdin);
        host.on_process("powershell", move |_, stdin| {
            stdin_ref
                .borrow_mut()
                .push(stdin.unwrap_or_default().to_owned());
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "C:/Users/alice/workspaces/team-two\r\n".into(),
                stderr: String::new(),
            })
        });
        let opened: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let opened_ref = Rc::clone(&opened);
        host.on_command("terminal.openAt", move |arg| {
            opened_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });
        let mut plugin = WorkspacePlugin::default();

        let opened_root = plugin
            .run_command(
                "view-open-terminal",
                &host.invocation(),
                Some("root:C:/Users/alice/workspaces/team-two"),
            )
            .unwrap();

        assert_eq!(
            opened_root.as_deref(),
            Some("C:/Users/alice/workspaces/team-two")
        );
        assert_eq!(
            *opened.borrow(),
            vec![Some("C:/Users/alice/workspaces/team-two".into())]
        );
        let calls = powershell_stdin.borrow();
        assert_eq!(calls.len(), 1);
        let payload: serde_json::Value = serde_json::from_str(&calls[0]).unwrap();
        assert_eq!(payload["ws_root"], "");
        assert_eq!(payload["iso_dir"], "C:/Users/alice/workspaces/team-two");
        assert_eq!(payload["workspace_json"], "");
        assert_eq!(payload["links"].as_array().unwrap().len(), 1);
        assert_eq!(payload["links"][0]["name"], "app-b");
        assert_eq!(payload["links"][0]["target"], "D:/repos/app-b");
        assert!(host.opened_projects().is_empty());
    }

    #[test]
    fn selected_workspace_explicit_root_refreshes_when_terminal_permission_is_denied() {
        let host = setup_managed_workspace_host();
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        host.on_process("sh", |args, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{}\n", args[4]),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        let opened = plugin
            .run_command(
                "view-open-terminal",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/team-two"),
            )
            .unwrap();

        assert_eq!(opened, None);
        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team-two")
        );
        assert_eq!(host.refreshed_views(), vec![VIEW_ID]);
        assert!(
            host.notifications()
                .iter()
                .any(|notification| notification.body.contains("ide.commands"))
        );
        assert!(host.opened_projects().is_empty());
    }

    #[test]
    fn switch_project_opens_selected_project() {
        let host = setup_workspace_host();
        host.set_setting("openInNewWindow", "true");
        host.answer_next_prompt(Some(&["/Users/alice/projects/app-b"]));

        let mut plugin = WorkspacePlugin::default();
        let out = plugin
            .run_command("switch-project", &host.invocation(), None)
            .unwrap();

        assert_eq!(out.as_deref(), Some("/Users/alice/projects/app-b"));
        assert_eq!(
            host.opened_projects(),
            vec![("/Users/alice/projects/app-b".into(), true)]
        );
    }

    #[test]
    fn view_open_project_decodes_managed_project_path() {
        let host = MockHost::install();
        let mut plugin = WorkspacePlugin::default();

        let opened = plugin
            .run_command(
                "view-open-project",
                &host.invocation(),
                Some(r#"managed:["/Users/alice/workspaces/team","/Users/alice/projects/app-a"]"#),
            )
            .unwrap();

        assert_eq!(opened.as_deref(), Some("/Users/alice/projects/app-a"));
        assert_eq!(
            host.opened_projects(),
            vec![("/Users/alice/projects/app-a".into(), false)]
        );
    }

    #[test]
    fn git_status_uses_sidebar_workspace_and_updates_tree_details() {
        let host = setup_managed_workspace_host();
        host.on_process("git", |args, _| {
            let dir = args.get(1).map(String::as_str).unwrap_or("");
            let stdout = if dir.ends_with("app-a") {
                "## main...origin/main [ahead 1]\n M src/lib.rs\n"
            } else {
                "## develop...origin/develop\n"
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("git-status", &host.invocation(), None)
            .unwrap();

        let output = host.output();
        let text = output
            .get(OUTPUT_CHANNEL)
            .expect("Workspace output channel");
        assert!(text.contains("app-a"));
        assert!(!text.contains("app-b"));
        assert!(text.contains("+1"));
        assert!(text.contains("1 modified"));

        let notifications = host.notifications();
        assert_eq!(notifications.len(), 2);
        assert_eq!(
            notifications[0].body,
            "Refreshing Git status for 1 repositories under `/Users/alice/workspaces/team`…"
        );
        assert_eq!(
            notifications[1].body,
            "Git status refreshed: 1 repositories checked, 1 with local changes. See Output › Workspace."
        );
        assert!(matches!(notifications[1].level, NotificationLevel::Info));

        let tasks = host.tasks();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].reports[0].0, 1);
        assert_eq!(
            tasks[0].reports[0].2.as_deref(),
            Some("Refreshing Git status: app-a (1/1)")
        );
        assert_eq!(
            tasks[0].reports.last().unwrap().2.as_deref(),
            Some("Git status refreshed")
        );
        assert!(tasks[0].ended);

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert!(view_html(&view).contains("main · 1 modified"));
    }

    #[test]
    fn git_status_reports_refresh_failures() {
        let host = setup_workspace_host();
        host.on_process("git", |args, _| {
            let dir = args.get(1).map(String::as_str).unwrap_or("");
            let output = if dir.ends_with("app-a") {
                ProcessOutput {
                    status: Some(0),
                    stdout: "## main...origin/main\n".into(),
                    stderr: String::new(),
                }
            } else {
                ProcessOutput {
                    status: Some(1),
                    stdout: String::new(),
                    stderr: "not a Git repository".into(),
                }
            };
            Ok(output)
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("git-status", &host.invocation(), None)
            .unwrap();

        let notifications = host.notifications();
        assert_eq!(notifications.len(), 2);
        assert!(matches!(
            notifications[1].level,
            NotificationLevel::Warning
        ));
        assert_eq!(
            notifications[1].body,
            "Git status refresh failed for 1 of 2 repositories. See Output › Workspace for details."
        );
        assert_eq!(
            host.tasks()[0].reports.last().unwrap().2.as_deref(),
            Some("Git status refresh failed")
        );
    }

    #[test]
    fn git_status_displays_summaries_for_windows_projects() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "ide.commands",
            "fs.read:C:/Users/alice",
            "process:git",
            "storage",
        ]);
        host.set_project_root(Some("C:/Users/alice/projects/app-a"));
        host.set_setting("isolatedWorkspaceDir", r#""C:/Users/alice/workspaces""#);
        host.add_external_file(
            "C:/Users/alice/workspaces/team/.openidea/workspace.json",
            r#"{"version":1,"name":"team","projects":["C:/Users/alice/projects/app-a"]}"#,
        );
        host.add_external_file("C:/Users/alice/projects/.openidea-workspace", "");
        host.add_external_file("C:/Users/alice/projects/app-a/Cargo.toml", "[package]");
        host.add_external_file(
            "C:/Users/alice/projects/app-a/.git/HEAD",
            "ref: refs/heads/main",
        );
        host.on_process("git", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "## main...origin/main\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("git-status", &host.invocation(), None)
            .unwrap();

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert_eq!(view_html(&view).matches("main · clean").count(), 1);
    }

    #[test]
    fn git_commands_detect_container_members_outside_fs_grant() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "ide.commands",
            "fs.read:C:/Users/alice",
            "process:git",
            "storage",
        ]);
        let workspace_root = "C:/Users/alice/.openidea/workspaces/taurusdb专家系统";
        let orchestrator = "D:/projects/taurus-ops-orchestrator";
        let knowledge_base = "D:/projects/taurus-ops-knowledge-base";
        let manifest = format!(
            r#"{{"version":1,"name":"taurusdb专家系统","projects":["{orchestrator}","{knowledge_base}"]}}"#
        );
        host.set_project_root(Some(workspace_root));
        host.set_setting(
            "isolatedWorkspaceDir",
            r#""C:/Users/alice/.openidea/workspaces""#,
        );
        host.add_file(WORKSPACE_FILE, &manifest);
        host.add_external_file(
            "C:/Users/alice/.openidea/workspaces/taurusdb专家系统/.openidea/workspace.json",
            &manifest,
        );
        for repo in [orchestrator, knowledge_base] {
            host.add_project(repo);
            host.add_dir(&format!("{repo}/.git"));
        }
        host.on_process("git", |args, _| {
            let stdout = if args.iter().any(|arg| arg == "pull") {
                "Already up to date.\n"
            } else {
                "## main...origin/main\n"
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        let status = plugin
            .run_command("git-status", &host.invocation(), None)
            .unwrap()
            .expect("member repositories should be detected for git status");
        assert!(status.contains("taurus-ops-orchestrator"));
        assert!(status.contains("taurus-ops-knowledge-base"));

        host.answer_next_prompt(Some(&["ok"]));
        let pull = plugin
            .run_command("git-pull", &host.invocation(), None)
            .unwrap()
            .expect("member repositories should be detected for git pull");
        assert!(pull.contains("0 updated, 2 up to date, 0 failed"));
        assert_eq!(host.process_runs().len(), 4);
        assert_eq!(host.tasks().len(), 2);
    }

    #[test]
    fn git_pull_respects_confirmation_and_runs_ff_only() {
        let host = setup_managed_workspace_host();
        host.answer_next_prompt(Some(&["ok"]));
        host.on_process("git", |args, _| {
            assert!(args.contains(&"pull".to_owned()));
            assert!(args.contains(&"--ff-only".to_owned()));
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "Already up to date.\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("git-pull", &host.invocation(), None)
            .unwrap();

        let output = host.output();
        let text = output
            .get(OUTPUT_CHANNEL)
            .expect("Workspace output channel");
        assert!(text.contains("0 updated, 1 up to date, 0 failed"));

        let notifications = host.notifications();
        assert_eq!(notifications.len(), 2);
        assert_eq!(
            notifications[0].body,
            "Pulling latest changes for 1 repositories under `/Users/alice/workspaces/team`…"
        );
        assert_eq!(
            notifications[1].body,
            "All 1 repositories are already up to date."
        );
        assert!(matches!(notifications[1].level, NotificationLevel::Info));
        assert_eq!(host.tasks()[0].reports[0].0, 1);
        assert_eq!(
            host.tasks()[0].reports[0].2.as_deref(),
            Some("Pulling latest changes: app-a (1/1)")
        );
        assert_eq!(
            host.tasks()[0].reports.last().unwrap().2.as_deref(),
            Some("All repositories up to date")
        );
        assert!(host.tasks()[0].ended);
    }

    #[test]
    fn git_pull_reports_updated_repositories() {
        let host = setup_workspace_host();
        host.answer_next_prompt(Some(&["ok"]));
        host.on_process("git", |args, _| {
            let dir = args.get(1).map(String::as_str).unwrap_or("");
            let stdout = if dir.ends_with("app-a") {
                "Updating abc1234..def5678\nFast-forward\n"
            } else {
                "Already up to date.\n"
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("git-pull", &host.invocation(), None)
            .unwrap();

        let notifications = host.notifications();
        assert_eq!(notifications.len(), 2);
        assert!(matches!(notifications[1].level, NotificationLevel::Info));
        assert_eq!(
            notifications[1].body,
            "Git pull completed: 1 updated, 1 already up to date. See Output › Workspace."
        );
    }

    #[test]
    fn git_pull_reports_failures() {
        let host = setup_workspace_host();
        host.answer_next_prompt(Some(&["ok"]));
        host.on_process("git", |args, _| {
            let dir = args.get(1).map(String::as_str).unwrap_or("");
            let output = if dir.ends_with("app-a") {
                ProcessOutput {
                    status: Some(0),
                    stdout: "Updating abc1234..def5678\nFast-forward\n".into(),
                    stderr: String::new(),
                }
            } else {
                ProcessOutput {
                    status: Some(1),
                    stdout: String::new(),
                    stderr: "Not possible to fast-forward, aborting.".into(),
                }
            };
            Ok(output)
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("git-pull", &host.invocation(), None)
            .unwrap();

        let notifications = host.notifications();
        assert_eq!(notifications.len(), 2);
        assert!(matches!(
            notifications[1].level,
            NotificationLevel::Warning
        ));
        assert_eq!(
            notifications[1].body,
            "Git pull failed for 1 of 2 repositories: 1 updated, 0 already up to date. See Output › Workspace for details."
        );
        assert_eq!(
            host.tasks()[0].reports.last().unwrap().2.as_deref(),
            Some("Git pull failed")
        );
    }

    #[test]
    fn show_info_outputs_workspace_summary() {
        let host = setup_workspace_host();
        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("show-info", &host.invocation(), None)
            .unwrap();

        let output = host.output();
        let text = output
            .get(OUTPUT_CHANNEL)
            .expect("Workspace output channel");
        assert!(text.contains("Workspace root : /Users/alice/projects"));
        assert!(text.contains("marker file"));
        assert!(text.contains("* app-a"));
        assert!(text.contains("  app-b"));
        assert!(!text.contains("scratch"));
    }

    #[test]
    fn open_terminal_in_shared_container_workspace_uses_isolated_symlink_dir() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.set_project_root(Some("/Users/alice/projects"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"taurusdb","projects":["/Users/alice/projects/blog","/Users/alice/projects/skillset"]}"#,
        );
        // Physical ~/projects also has unrelated folders (pi-harness, workspace-plugin)
        host.add_external_file("/Users/alice/projects/blog/README.md", "");
        host.add_external_file("/Users/alice/projects/skillset/README.md", "");
        host.add_external_file("/Users/alice/projects/pi-harness/README.md", "");
        host.add_external_file("/Users/alice/projects/workspace-plugin/Cargo.toml", "");

        let sh_args: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let sh_ref = Rc::clone(&sh_args);
        host.on_process("sh", move |args, _| {
            sh_ref.borrow_mut().push(args.to_vec());
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/.openidea/workspaces/taurusdb\n".into(),
                stderr: String::new(),
            })
        });

        let opened_term: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let term_ref = Rc::clone(&opened_term);
        host.on_command("terminal.openAt", move |arg| {
            term_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });

        let mut plugin = WorkspacePlugin::default();
        let dir = plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap()
            .unwrap();

        assert_eq!(dir, "/Users/alice/.openidea/workspaces/taurusdb");
        assert_eq!(*opened_term.borrow(), vec![Some(dir.clone())]);

        let recorded = sh_args.borrow();
        assert_eq!(recorded.len(), 1);
        // Positional args after `_`: <ws_root> <iso_dir> "blog" <blog_path> "skillset" <skillset_path>
        assert_eq!(recorded[0][3], "/Users/alice/projects");
        assert_eq!(recorded[0][4], "~/.openidea/workspaces/taurusdb");
        assert_eq!(
            &recorded[0][5..],
            &[
                "blog".to_owned(),
                "/Users/alice/projects/blog".to_owned(),
                "skillset".to_owned(),
                "/Users/alice/projects/skillset".to_owned(),
            ]
        );

        // Also synced [terminal] startDirectory in .openidea/settings.toml so built-in Terminal opens there too.
        let settings_text = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert!(
            settings_text
                .contains("startDirectory = \"/Users/alice/.openidea/workspaces/taurusdb\"")
        );
    }

    #[test]
    fn open_terminal_in_standalone_container_syncs_in_place() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.set_project_root(Some("/Users/alice/workspaces/taurus"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"taurus","projects":["/Users/alice/projects/blog","/Users/alice/projects/skillset"]}"#,
        );

        host.on_process("sh", |args, _| {
            assert_eq!(args[3], "/Users/alice/workspaces/taurus");
            assert_eq!(args[4], "/Users/alice/workspaces/taurus");
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/taurus\n".into(),
                stderr: String::new(),
            })
        });
        host.on_command("terminal.openAt", |_| Ok(None));

        let mut plugin = WorkspacePlugin::default();
        let dir = plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap();
        assert_eq!(dir.as_deref(), Some("/Users/alice/workspaces/taurus"));
    }

    #[test]
    fn create_workspace_starts_empty_without_switching_projects() {
        let host = setup_workspace_host();
        let host = host.with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.answer_next_prompt(Some(&["taurus"]));

        let captured_stdin: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let stdin_ref = Rc::clone(&captured_stdin);
        let call_count: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
        let count_ref = Rc::clone(&call_count);
        host.on_process("sh", move |args, stdin| {
            let idx = {
                let mut count = count_ref.borrow_mut();
                let current = *count;
                *count += 1;
                current
            };
            if idx == 0 {
                assert_eq!(args[3], "~/.openidea/workspaces/taurus");
                assert_eq!(args.len(), 4);
                *stdin_ref.borrow_mut() = stdin.map(str::to_owned);
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "/Users/alice/.openidea/workspaces/taurus\n".into(),
                    stderr: String::new(),
                })
            } else {
                assert_eq!(args[3], "/Users/alice/.openidea/workspaces/taurus");
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "6 0\n".into(),
                    stderr: String::new(),
                })
            }
        });

        let mut plugin = WorkspacePlugin::default();
        let created = plugin
            .run_command("create-workspace", &host.invocation(), None)
            .unwrap();
        assert_eq!(
            created.as_deref(),
            Some("/Users/alice/.openidea/workspaces/taurus")
        );
        assert!(host.opened_projects().is_empty());
        assert_eq!(host.refreshed_views(), vec![VIEW_ID]);
        assert_eq!(host.revealed_views(), vec![VIEW_ID]);
        let json = captured_stdin
            .borrow()
            .clone()
            .expect("workspace.json stdin");
        assert!(json.contains("\"name\": \"taurus\""));
        let manifest: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(manifest["projects"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn selected_workspace_open_expands_tilde_root_for_host_ui() {
        let host = setup_managed_workspace_host();
        host.on_process("sh", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice\n".into(),
                stderr: String::new(),
            })
        });
        let project = host.invocation().project().unwrap();
        let project_root = project.root().unwrap();
        let choice = WorkspaceChoice {
            root: "~/.openidea/workspaces/plugins".into(),
            name: "plugins".into(),
            members: vec!["/Users/alice/projects/app-b".into()],
        };
        let mut plugin = WorkspacePlugin::default();

        plugin
            .open_workspace_project(&project, &project_root, &choice)
            .unwrap();

        assert_eq!(
            host.opened_projects(),
            vec![(
                "/Users/alice/.openidea/workspaces/plugins".into(),
                false
            )]
        );
    }

    #[test]
    fn workspace_toggle_only_changes_expansion() {
        let host = setup_managed_workspace_host();
        host.add_file(
            SETTINGS_FILE,
            "[terminal]\nstartDirectory = \"/Users/alice/workspaces/team\"\n",
        );
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        let process_args: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let process_ref = Rc::clone(&process_args);
        host.on_process("sh", move |args, _| {
            process_ref.borrow_mut().push(args.to_vec());
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{}\n", args[4]),
                stderr: String::new(),
            })
        });
        let opened_terminals: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let terminal_ref = Rc::clone(&opened_terminals);
        host.on_command("terminal.openAt", move |arg| {
            terminal_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });
        let mut plugin = WorkspacePlugin::default();
        plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        process_args.borrow_mut().clear();
        let message = r#"{"action":"toggle","key":"root:/Users/alice/workspaces/team-two"}"#;

        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Message(message.into()),
                &host.invocation(),
            )
            .unwrap();

        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        assert!(
            plugin
                .collapsed
                .contains("root:/Users/alice/workspaces/team-two")
        );
        assert!(process_args.borrow().is_empty());
        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(
            read_terminal_start_directory(&settings).as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        assert!(opened_terminals.borrow().is_empty());
        assert!(host.opened_projects().is_empty());
        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert!(view_html(&view).contains(
            "class=\"workspace-row selected\" data-key=\"root:/Users/alice/workspaces/team\""
        ));

        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Message(message.into()),
                &host.invocation(),
            )
            .unwrap();

        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        assert!(
            plugin
                .expanded
                .contains("root:/Users/alice/workspaces/team-two")
        );
        let process_count = process_args.borrow().len();
        assert!(opened_terminals.borrow().is_empty());
        assert!(host.opened_projects().is_empty());

        for event in [
            Event::EditorFocused(None),
            Event::Other {
                kind: "settings-changed".into(),
                data: "[]".into(),
            },
        ] {
            plugin.handle_events(&[event], &host.invocation());
            assert_eq!(process_args.borrow().len(), process_count);
            let settings = host
                .invocation()
                .project()
                .unwrap()
                .read_file(SETTINGS_FILE)
                .unwrap();
            assert_eq!(
                read_terminal_start_directory(&settings).as_deref(),
                Some("/Users/alice/workspaces/team")
            );
        }
    }

    #[test]
    fn active_container_stays_current_after_other_selection_and_toggle() {
        let host = setup_managed_workspace_host();
        host.set_project_root(Some("/Users/alice/workspaces/team"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"team","projects":["/Users/alice/projects/app-a"]}"#,
        );
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        host.on_process("sh", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();
        plugin.selected_workspace = Some("/Users/alice/workspaces/team-two".into());
        let message = r#"{"action":"toggle","key":"root:/Users/alice/workspaces/team-two"}"#;

        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Message(message.into()),
                &host.invocation(),
            )
            .unwrap();
        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();

        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        assert!(view_html(&view).contains(
            "class=\"workspace-row selected\" data-key=\"root:/Users/alice/workspaces/team\""
        ));
        assert!(host.opened_projects().is_empty());
    }

    #[test]
    fn switch_workspace_requires_confirmation_before_opening_project() {
        let host = setup_managed_workspace_host();
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        host.on_process("sh", |args, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{}\n", args[4]),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();
        plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let message = r#"{"action":"switch","key":"root:/Users/alice/workspaces/team-two"}"#;

        host.answer_next_prompt(None);
        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Message(message.into()),
                &host.invocation(),
            )
            .unwrap();
        assert!(host.opened_projects().is_empty());
        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team")
        );

        host.answer_next_prompt(Some(&["ok"]));
        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Message(message.into()),
                &host.invocation(),
            )
            .unwrap();
        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team-two")
        );
        assert_eq!(
            host.opened_projects(),
            vec![("/Users/alice/workspaces/team-two".into(), false)]
        );
    }

    #[test]
    fn selected_workspace_active_commands_preserve_terminal_directory() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "events",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.set_project_root(Some("/Users/alice/projects"));
        host.set_setting("isolatedWorkspaceDir", r#""/Users/alice/workspaces""#);
        host.set_setting("autoSwitchNamedWorkspace", "false");
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"active","projects":["/Users/alice/projects/app-a"]}"#,
        );
        host.add_external_file("/Users/alice/projects/app-a/Cargo.toml", "[package]");
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        host.on_process("sh", |args, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{}\n", args[4]),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();
        plugin
            .select_workspace_root(
                &host.invocation(),
                "/Users/alice/workspaces/team-two",
            )
            .unwrap();
        assert_eq!(host.process_runs().len(), 1);
        assert!(host.opened_projects().is_empty());

        let assert_selected_directory = || {
            let settings = host
                .invocation()
                .project()
                .unwrap()
                .read_file(SETTINGS_FILE)
                .unwrap();
            assert_eq!(
                read_terminal_start_directory(&settings).as_deref(),
                Some("/Users/alice/workspaces/team-two")
            );
        };
        assert_selected_directory();

        plugin.handle_events(&[Event::EditorFocused(None)], &host.invocation());
        assert_eq!(host.process_runs().len(), 2);
        assert_selected_directory();
        plugin.handle_events(
            &[Event::Other {
                kind: "settings-changed".into(),
                data: "[]".into(),
            }],
            &host.invocation(),
        );
        assert_eq!(host.process_runs().len(), 2);
        assert_selected_directory();

        let synced = plugin
            .run_command("sync-links", &host.invocation(), None)
            .unwrap();
        assert_eq!(synced.as_deref(), Some("/Users/alice/workspaces/active"));
        assert_eq!(host.process_runs().len(), 3);
        assert_selected_directory();

        let switched = plugin
            .run_command("switch-named-workspace", &host.invocation(), None)
            .unwrap();
        assert_eq!(switched.as_deref(), Some("/Users/alice/workspaces/active"));
        assert_eq!(host.process_runs().len(), 4);
        assert_eq!(
            host.opened_projects(),
            vec![("/Users/alice/workspaces/active".into(), false)]
        );
        assert_selected_directory();
        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team-two")
        );
    }

    #[test]
    fn selected_workspace_delete_clears_then_falls_back() {
        let host = setup_managed_workspace_host();
        host.add_external_file(
            "/Users/alice/workspaces/team-two/.openidea/workspace.json",
            r#"{"version":1,"name":"team-two","projects":["/Users/alice/projects/app-b"]}"#,
        );
        host.on_process("sh", |args, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: if args.len() > 4 {
                    format!("{}\n", args[4])
                } else {
                    String::new()
                },
                stderr: String::new(),
            })
        });
        host.answer_next_prompt(Some(&["ok"]));
        let mut plugin = WorkspacePlugin::default();
        plugin.selected_workspace = Some("/Users/alice/workspaces/team".into());
        let key = path_key("/Users/alice/workspaces/team");
        plugin
            .synced_fingerprints
            .insert(key.clone(), "stale".into());
        plugin.sync_states.insert(
            key.clone(),
            SyncState::Synced("/Users/alice/workspaces/team".into()),
        );

        let deleted = plugin
            .run_command(
                "delete-workspace",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/team"),
            )
            .unwrap();
        assert_eq!(deleted.as_deref(), Some("/Users/alice/workspaces/team"));
        assert_eq!(plugin.selected_workspace, None);
        assert!(!plugin.synced_fingerprints.contains_key(&key));
        assert!(!plugin.sync_states.contains_key(&key));

        host.add_external_file("/Users/alice/workspaces/team/.openidea/workspace.json", "");
        plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team-two")
        );
    }

    #[test]
    fn selected_workspace_delete_failure_or_cancel_preserves_selection() {
        {
            let host = setup_managed_workspace_host();
            host.on_process("sh", |_, _| {
                Ok(ProcessOutput {
                    status: Some(2),
                    stdout: String::new(),
                    stderr: "permission denied".into(),
                })
            });
            host.answer_next_prompt(Some(&["ok"]));
            let mut plugin = WorkspacePlugin::default();
            plugin.selected_workspace = Some("/Users/alice/workspaces/team".into());

            plugin
                .run_command(
                    "delete-workspace",
                    &host.invocation(),
                    Some("root:/Users/alice/workspaces/team"),
                )
                .unwrap_err();
            assert_eq!(
                plugin.selected_workspace.as_deref(),
                Some("/Users/alice/workspaces/team")
            );
        }
        {
            let host = setup_managed_workspace_host();
            host.answer_next_prompt(None);
            let mut plugin = WorkspacePlugin::default();
            plugin.selected_workspace = Some("/Users/alice/workspaces/team".into());

            let deleted = plugin
                .run_command(
                    "delete-workspace",
                    &host.invocation(),
                    Some("root:/Users/alice/workspaces/team"),
                )
                .unwrap();
            assert_eq!(deleted, None);
            assert_eq!(
                plugin.selected_workspace.as_deref(),
                Some("/Users/alice/workspaces/team")
            );
        }
    }

    #[test]
    fn selected_workspace_last_manifest_disappearance_clears_managed_setting() {
        let host = setup_managed_workspace_host();
        host.add_file(
            SETTINGS_FILE,
            "[terminal]\nstartDirectory = \"/Users/alice/workspaces/team\"\n",
        );
        host.on_process("sh", |args, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{}\n", args[4]),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();
        plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert_eq!(
            plugin.selected_workspace.as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(
            read_terminal_start_directory(&settings).as_deref(),
            Some("/Users/alice/workspaces/team")
        );

        host.add_external_file("/Users/alice/workspaces/team/.openidea/workspace.json", "");
        plugin.render(VIEW_ID, None, &host.invocation()).unwrap();

        assert_eq!(plugin.selected_workspace, None);
        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(read_terminal_start_directory(&settings), None);
    }

    #[test]
    fn many_projects_default_to_collapsed_and_remember_manual_toggles() {
        let host = setup_managed_workspace_host();
        host.on_process("sh", |args, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: format!("{}\n", args[4]),
                stderr: String::new(),
            })
        });
        let mut members = vec![
            "/Users/alice/projects/app-a".to_owned(),
            "/Users/alice/projects/app-b".to_owned(),
        ];
        for index in 0..13 {
            let path = format!("/Users/alice/projects/project-{index}");
            host.add_external_file(&format!("{path}/Cargo.toml"), "[package]");
            members.push(path);
        }
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            &serde_json::json!({"version":1,"name":"team","projects":members}).to_string(),
        );
        let mut plugin = WorkspacePlugin::default();
        let key = "root:/Users/alice/workspaces/team";

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);
        assert!(html.contains("aria-expanded=\"false\""));
        assert!(!html.contains("class=\"project-row\""));

        let message = format!(r#"{{"action":"toggle","key":"{key}"}}"#);
        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Message(message.clone()),
                &host.invocation(),
            )
            .unwrap();
        assert!(plugin.expanded.contains(key));
        let expanded = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert_eq!(
            view_html(&expanded)
                .matches("class=\"project-row\"")
                .count(),
            15
        );

        plugin
            .handle(VIEW_ID, ViewEvent::Message(message), &host.invocation())
            .unwrap();
        assert!(plugin.collapsed.contains(key));
        let collapsed = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert!(!view_html(&collapsed).contains("class=\"project-row\""));
    }

    #[test]
    fn blank_area_message_creates_workspace_without_switching() {
        let host = setup_workspace_host().with_capabilities(&[
            "project.read",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.answer_next_prompt(Some(&["taurus"]));
        host.on_process("sh", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/.openidea/workspaces/taurus\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Message(r#"{"action":"new","key":""}"#.into()),
                &host.invocation(),
            )
            .unwrap();

        assert!(host.opened_projects().is_empty());
        assert_eq!(host.refreshed_views(), vec![VIEW_ID]);
    }

    fn setup_managed_workspace_host() -> MockHost {
        let host = setup_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "fs.read:/Users/alice",
            "process:git",
            "process:sh",
            "storage",
        ]);
        host.set_setting("isolatedWorkspaceDir", r#""/Users/alice/workspaces""#);
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            r#"{"version":1,"name":"team","projects":["/Users/alice/projects/app-a"]}"#,
        );
        host
    }

    #[test]
    fn add_managed_project_resolves_tilde_workspace_root_for_directory_picker() {
        let host = setup_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.set_project_root(Some("~/.openidea/workspaces/taurus"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"taurus","projects":[]}"#,
        );
        host.answer_next_prompt(Some(&["/Users/alice/projects/app-b"]));
        host.on_process("sh", |args, _| {
            let stdout = if args.len() == 2 && args[0] == "-c" {
                "/Users/alice\n"
            } else {
                "/Users/alice/.openidea/workspaces/taurus\n"
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        });
        host.on_command("project.attachFolder", |arg| {
            assert_eq!(arg, Some("/Users/alice/projects/app-b"));
            Ok(None)
        });
        let mut plugin = WorkspacePlugin::default();

        let added = plugin
            .run_command(
                "add-managed-project",
                &host.invocation(),
                Some("root:~/.openidea/workspaces/taurus"),
            )
            .unwrap();

        assert_eq!(added.as_deref(), Some("/Users/alice/projects/app-b"));
    }

    #[test]
    fn managed_project_add_and_remove_update_selected_workspace() {
        let host = setup_managed_workspace_host();
        let writes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let writes_ref = Rc::clone(&writes);
        host.on_process("sh", move |_, stdin| {
            writes_ref
                .borrow_mut()
                .push(stdin.unwrap_or_default().to_owned());
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        host.answer_next_prompt(Some(&["/Users/alice/workspaces/team"]));
        host.answer_next_prompt(Some(&["/Users/alice/projects/app-b"]));
        let added = plugin
            .run_command("add-managed-project", &host.invocation(), None)
            .unwrap();
        assert_eq!(added.as_deref(), Some("/Users/alice/projects/app-b"));
        assert!(writes.borrow()[0].contains("/Users/alice/projects/app-b"));

        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            r#"{"version":1,"name":"team","projects":["/Users/alice/projects/app-a","/Users/alice/projects/app-b"]}"#,
        );
        host.answer_next_prompt(Some(&["/Users/alice/workspaces/team"]));
        host.answer_next_prompt(Some(&["/Users/alice/projects/app-b"]));
        let removed = plugin
            .run_command("remove-managed-project", &host.invocation(), None)
            .unwrap();
        assert_eq!(removed.as_deref(), Some("/Users/alice/projects/app-b"));
        let writes = writes.borrow();
        assert!(writes[1].contains("/Users/alice/projects/app-a"));
        assert!(!writes[1].contains("/Users/alice/projects/app-b"));
    }

    #[test]
    fn add_project_context_skips_workspace_picker() {
        let host = setup_managed_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:git",
            "process:sh",
            "storage",
        ]);
        let attached: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let attached_ref = Rc::clone(&attached);
        host.on_command("project.attachFolder", move |arg| {
            attached_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });
        host.on_process("sh", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();
        host.answer_next_prompt(Some(&["/Users/alice/projects/app-b"]));

        let added = plugin
            .run_command(
                "add-managed-project",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/team"),
            )
            .unwrap();

        assert_eq!(added.as_deref(), Some("/Users/alice/projects/app-b"));
        assert_eq!(
            *attached.borrow(),
            vec![Some("/Users/alice/projects/app-b".into())]
        );
    }

    #[test]
    fn active_managed_workspace_syncs_native_project_before_links() {
        let host = setup_managed_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.set_project_root(Some("/Users/alice/workspaces/team"));
        host.set_setting("autoAttachAdded", "false");
        let initial = r#"{"version":1,"name":"team","projects":["/Users/alice/projects/app-a"]}"#;
        host.add_file(WORKSPACE_FILE, initial);
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            initial,
        );
        let events: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let writes: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let args_history: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let attach_events = Rc::clone(&events);
        host.on_command("project.attachFolder", move |arg| {
            attach_events
                .borrow_mut()
                .push(format!("attach:{}", arg.unwrap_or_default()));
            Ok(None)
        });
        let remove_events = Rc::clone(&events);
        host.on_command("workspace.removeProject", move |arg| {
            remove_events
                .borrow_mut()
                .push(format!("remove:{}", arg.unwrap_or_default()));
            Ok(None)
        });
        let link_events = Rc::clone(&events);
        let link_writes = Rc::clone(&writes);
        let link_args = Rc::clone(&args_history);
        host.on_process("sh", move |args, stdin| {
            link_events.borrow_mut().push("links".into());
            link_args.borrow_mut().push(args.to_vec());
            link_writes
                .borrow_mut()
                .push(stdin.unwrap_or_default().to_owned());
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        host.answer_next_prompt(Some(&["/Users/alice/projects/app-b"]));
        let added = plugin
            .run_command(
                "add-managed-project",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/team"),
            )
            .unwrap();
        assert_eq!(added.as_deref(), Some("/Users/alice/projects/app-b"));
        assert_eq!(&*events.borrow(), &["attach:/Users/alice/projects/app-b", "links"]);
        assert!(writes.borrow()[0].is_empty());
        assert!(args_history.borrow()[0].contains(&"/Users/alice/projects/app-b".into()));

        let two_members = r#"{"version":1,"name":"team","projects":["/Users/alice/projects/app-a","/Users/alice/projects/app-b"]}"#;
        host.add_file(WORKSPACE_FILE, two_members);
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            two_members,
        );
        let removed = plugin
            .run_command(
                "view-remove-managed-project",
                &host.invocation(),
                Some(&workspace_item_key(
                    "managed",
                    "/Users/alice/workspaces/team",
                    "/Users/alice/projects/app-b",
                )),
            )
            .unwrap();
        assert_eq!(removed.as_deref(), Some("/Users/alice/projects/app-b"));
        assert_eq!(
            &*events.borrow(),
            &[
                "attach:/Users/alice/projects/app-b",
                "links",
                "remove:/Users/alice/projects/app-b",
                "links",
            ]
        );
        assert!(writes.borrow()[1].is_empty());
        assert!(!args_history.borrow()[1].contains(&"/Users/alice/projects/app-b".into()));
    }

    #[test]
    fn managed_remove_hides_unlisted_discovered_projects() {
        let host = setup_managed_workspace_host();
        host.set_project_root(Some("/Users/alice/workspaces/team"));
        let manifest =
            r#"{"version":1,"name":"team","projects":["/Users/alice/workspaces/team/app-a"]}"#;
        host.add_file(WORKSPACE_FILE, manifest);
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            manifest,
        );
        host.add_external_file("/Users/alice/workspaces/team/app-a/Cargo.toml", "[package]");
        host.add_external_file("/Users/alice/workspaces/team/app-b/Cargo.toml", "[package]");
        host.on_process("sh", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);

        assert!(html.contains(">app-a</span>"));
        assert!(
            !html.contains(">app-b</span>"),
            "unlisted discovered project leaked into managed view"
        );
    }

    #[test]
    fn managed_remove_clears_added_state() {
        let host = setup_managed_workspace_host();
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            r#"{"version":1,"name":"team","projects":["/Users/alice/projects/app-a","/Users/alice/projects/app-b"]}"#,
        );
        state::add_project(
            "/Users/alice/workspaces/team",
            "/Users/alice/projects/app-b",
        );
        host.on_process("sh", |_, _| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        plugin
            .run_command(
                "view-remove-managed-project",
                &host.invocation(),
                Some(&workspace_item_key(
                    "managed",
                    "/Users/alice/workspaces/team",
                    "/Users/alice/projects/app-b",
                )),
            )
            .unwrap();

        assert!(
            !state::get_added_projects("/Users/alice/workspaces/team")
                .iter()
                .any(|path| paths_equal(path, "/Users/alice/projects/app-b"))
        );
    }

    #[test]
    fn context_menu_removes_project_from_owning_workspace() {
        let host = setup_managed_workspace_host();
        host.add_external_file(
            "/Users/alice/workspaces/team/.openidea/workspace.json",
            r#"{"version":1,"name":"team","projects":["/Users/alice/projects/app-a","/Users/alice/projects/app-b"]}"#,
        );
        let captured_stdin: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let stdin_ref = Rc::clone(&captured_stdin);
        host.on_process("sh", move |_, stdin| {
            *stdin_ref.borrow_mut() = stdin.map(str::to_owned);
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();

        let removed = plugin
            .run_command(
                "view-remove-managed-project",
                &host.invocation(),
                Some(&workspace_item_key(
                    "managed",
                    "/Users/alice/workspaces/team",
                    "/Users/alice/projects/app-b",
                )),
            )
            .unwrap();

        assert_eq!(removed.as_deref(), Some("/Users/alice/projects/app-b"));
        let json = captured_stdin
            .borrow()
            .clone()
            .expect("workspace.json stdin");
        assert!(json.contains("/Users/alice/projects/app-a"));
        assert!(!json.contains("/Users/alice/projects/app-b"));
    }

    #[test]
    fn delete_workspace_context_requires_confirmation_without_workspace_picker() {
        let host = setup_managed_workspace_host();
        let deleted: Rc<RefCell<Vec<Vec<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let deleted_ref = Rc::clone(&deleted);
        host.on_process("sh", move |args, _| {
            deleted_ref.borrow_mut().push(args.to_vec());
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/workspaces/team\n".into(),
                stderr: String::new(),
            })
        });
        let mut plugin = WorkspacePlugin::default();
        host.answer_next_prompt(Some(&["ok"]));

        let deleted_root = plugin
            .run_command(
                "delete-workspace",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/team"),
            )
            .unwrap();
        assert_eq!(
            deleted_root.as_deref(),
            Some("/Users/alice/workspaces/team")
        );
        let calls = deleted.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0][3], "/Users/alice/workspaces/team");
    }

    #[test]
    fn delete_workspace_failure_is_reported_to_the_view() {
        let host = setup_managed_workspace_host();
        host.on_process("sh", |_, _| {
            Ok(ProcessOutput {
                status: Some(2),
                stdout: String::new(),
                stderr: "permission denied".into(),
            })
        });
        host.answer_next_prompt(Some(&["ok"]));
        let mut plugin = WorkspacePlugin::default();

        let error = plugin
            .run_command(
                "delete-workspace",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/team"),
            )
            .expect_err("delete failure must reach the Workspace view");

        assert!(matches!(
            error,
            Error::Failed(message) if message == "permission denied"
        ));
    }

    #[test]
    fn activate_and_files_changed_auto_sync_workspace_settings() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "events",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.set_project_root(Some("/Users/alice/workspace"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"taurus","projects":["/Users/alice/projects/blog"]}"#,
        );
        host.on_process("sh", |args, _| {
            assert_eq!(args[3], "/Users/alice/workspace");
            assert_eq!(args[4], "~/.openidea/workspaces/taurus");
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "/Users/alice/.openidea/workspaces/taurus\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .activate(&host.context("youweichen.workspace"))
            .unwrap();

        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert!(settings.contains("startDirectory = \"/Users/alice/.openidea/workspaces/taurus\""));
        assert_eq!(host.process_runs().len(), 1);

        // Non-force wakeup event with same fingerprint is an O(1) no-op (does not re-run sh).
        plugin.handle_events(&[Event::EditorFocused(None)], &host.invocation());
        assert_eq!(host.process_runs().len(), 1);

        // Simulate workspace.json updated via Manage Workspace… -> forces re-sync!
        plugin.handle_events(
            &[Event::FilesChanged(openidea_plugin::FilesChanged {
                modified: vec!["/Users/alice/workspace/.openidea/workspace.json".into()],
                ..Default::default()
            })],
            &host.invocation(),
        );
        assert_eq!(host.process_runs().len(), 2);
        assert_eq!(host.refreshed_views(), vec![VIEW_ID]);
    }

    #[test]
    fn open_terminal_falls_back_when_process_sh_denied() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "ide.commands",
            "fs.read:/Users/alice",
            "storage",
        ]);
        host.set_project_root(Some("/Users/alice/projects"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"blog-ws","projects":["/Users/alice/projects/blog"]}"#,
        );
        host.add_external_file("/Users/alice/projects/blog/README.md", "");

        let opened: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let oref = Rc::clone(&opened);
        host.on_command("terminal.openAt", move |arg| {
            oref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });

        let mut plugin = WorkspacePlugin::default();
        let dir = plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap();
        assert_eq!(dir.as_deref(), Some("/Users/alice/projects"));
        assert_eq!(*opened.borrow(), vec![Some("/Users/alice/projects".into())]);
        assert!(
            host.notifications()
                .iter()
                .any(|n| n.body.contains("process:sh"))
        );
    }

    #[test]
    fn windows_container_workspace_uses_powershell_junctions_and_syncs_settings() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "events",
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some(r"C:\Users\alice\workspace"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"测试工作区","projects":["D:\\repos\\api","D:/repos/web/"]}"#,
        );

        let ps_calls: Rc<RefCell<Vec<(Vec<String>, Option<String>)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let ps_ref = Rc::clone(&ps_calls);
        host.on_process("powershell", move |args, stdin| {
            ps_ref
                .borrow_mut()
                .push((args.to_vec(), stdin.map(str::to_owned)));
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "C:\\Users\\alice\\.openidea\\workspaces\\测试工作区\r\n".into(),
                stderr: String::new(),
            })
        });

        let opened_term: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
        let term_ref = Rc::clone(&opened_term);
        host.on_command("terminal.openAt", move |arg| {
            term_ref.borrow_mut().push(arg.map(str::to_owned));
            Ok(None)
        });

        let mut plugin = WorkspacePlugin::default();
        let dir = plugin
            .run_command("open-terminal", &host.invocation(), None)
            .unwrap()
            .unwrap();

        assert_eq!(dir, r"C:\Users\alice\.openidea\workspaces\测试工作区");
        assert_eq!(*opened_term.borrow(), vec![Some(dir.clone())]);

        let calls = ps_calls.borrow();
        assert_eq!(calls.len(), 1);
        let payload: serde_json::Value =
            serde_json::from_str(calls[0].1.as_deref().expect("powershell json stdin")).unwrap();
        assert_eq!(payload["ws_root"], r"C:\Users\alice\workspace");
        assert_eq!(payload["iso_dir"], "~/.openidea/workspaces/测试工作区");
        assert_eq!(payload["links"][0]["name"], "api");
        assert_eq!(payload["links"][0]["target"], r"D:\repos\api");
        assert_eq!(payload["links"][1]["name"], "web");
        assert_eq!(payload["links"][1]["target"], "D:/repos/web");

        let settings_text = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(
            read_terminal_start_directory(&settings_text).as_deref(),
            Some(r"C:\Users\alice\.openidea\workspaces\测试工作区")
        );
    }

    #[test]
    fn windows_attached_workspace_syncs_and_clears_settings_on_detach() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "events",
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some(r"C:\Users\alice\workspace\backend"));
        // Attached workspace with empty name + mixed slashes/case: must project under `backend`, NOT `workspace`.
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"","projects":["c:/Users/alice/workspace/backend","D:\\repos\\frontend"]}"#,
        );

        let ps_stdins: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let stdin_ref = Rc::clone(&ps_stdins);
        host.on_process("powershell", move |_args, stdin| {
            stdin_ref
                .borrow_mut()
                .push(stdin.unwrap_or_default().to_owned());
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "C:\\Users\\alice\\.openidea\\workspaces\\backend\r\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .activate(&host.context("youweichen.workspace"))
            .unwrap();

        let payload: serde_json::Value = serde_json::from_str(&ps_stdins.borrow()[0]).unwrap();
        assert_eq!(payload["ws_root"], "");
        assert_eq!(payload["iso_dir"], "~/.openidea/workspaces/backend");
        assert_eq!(payload["links"][0]["name"], "backend");
        assert_eq!(payload["links"][1]["name"], "frontend");

        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(
            read_terminal_start_directory(&settings).as_deref(),
            Some(r"C:\Users\alice\.openidea\workspaces\backend")
        );

        // Detach back to a single project: managed startDirectory is removed cleanly.
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"backend","projects":["C:\\Users\\alice\\workspace\\backend"]}"#,
        );
        plugin.handle_events(
            &[Event::FilesChanged(openidea_plugin::FilesChanged {
                modified: vec![r"C:\Users\alice\workspace\backend\.openidea\workspace.json".into()],
                ..Default::default()
            })],
            &host.invocation(),
        );
        let cleared = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(read_terminal_start_directory(&cleared), None);
    }

    #[test]
    fn windows_falls_back_to_sh_when_powershell_denied_and_notifies_powershell_when_both_denied() {
        // Fallback to sh (Git Bash) when powershell is denied but sh is granted
        {
            let host = MockHost::install().with_capabilities(&[
                "project.read",
                "project.write",
                "ide.commands",
                "process:sh",
                "storage",
            ]);
            host.set_project_root(Some(r"C:\Users\alice\workspace"));
            host.add_file(
                WORKSPACE_FILE,
                r#"{"version":1,"name":"taurus","projects":["D:\\repos\\api"]}"#,
            );
            host.on_process("sh", |args, _| {
                assert_eq!(args[3], r"C:\Users\alice\workspace");
                assert_eq!(args[4], "~/.openidea/workspaces/taurus");
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "C:\\Users\\alice\\.openidea\\workspaces\\taurus\n".into(),
                    stderr: String::new(),
                })
            });
            host.on_command("terminal.openAt", |_| Ok(None));

            let mut plugin = WorkspacePlugin::default();
            let dir = plugin
                .run_command("open-terminal", &host.invocation(), None)
                .unwrap();
            assert_eq!(
                dir.as_deref(),
                Some(r"C:\Users\alice\.openidea\workspaces\taurus")
            );
        }

        // Both powershell and sh denied -> notifies user to grant `process:powershell`
        {
            let host =
                MockHost::install().with_capabilities(&["project.read", "ide.commands", "storage"]);
            host.set_project_root(Some(r"C:\Users\alice\workspace"));
            host.add_file(
                WORKSPACE_FILE,
                r#"{"version":1,"name":"taurus","projects":["D:\\repos\\api"]}"#,
            );
            host.on_command("terminal.openAt", |_| Ok(None));

            let mut plugin = WorkspacePlugin::default();
            let dir = plugin
                .run_command("open-terminal", &host.invocation(), None)
                .unwrap();
            assert_eq!(dir.as_deref(), Some(r"C:\Users\alice\workspace"));
            assert!(
                host.notifications()
                    .iter()
                    .any(|n| n.body.contains("process:powershell"))
            );
        }
    }

    #[test]
    fn windows_container_render_deduplicates_junctions_reported_as_directories() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "fs.read:C:\\Users\\alice",
            "storage",
        ]);
        host.set_project_root(Some(r"C:\Users\alice\workspace"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"taurus","projects":["D:\\repos\\api","D:\\repos\\web"]}"#,
        );
        // Simulate Windows junctions inside `C:\Users\alice\workspace` appearing as directories.
        host.add_external_file(
            r"C:\Users\alice\workspace\api\.git\HEAD",
            "ref: refs/heads/main",
        );
        host.add_external_file(r"C:\Users\alice\workspace\web\package.json", "{}");

        let mut plugin = WorkspacePlugin::default();
        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);
        assert!(html.contains(">taurus</span>"));
        for path in [r"D:\repos\api", r"D:\repos\web"] {
            let key = workspace_item_key("managed", r"C:\Users\alice\workspace", path);
            assert!(html.contains(&workspace_html::escape(&key)));
        }
    }

    #[test]
    fn windows_create_workspace_uses_powershell_without_switching_projects() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:C:\\Users\\alice",
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some(r"C:\Users\alice\projects\app-a"));
        host.add_external_file(r"C:\Users\alice\projects\.openidea-workspace", "");
        host.add_external_file(r"C:\Users\alice\projects\app-a\Cargo.toml", "[package]");
        host.add_external_file(r"C:\Users\alice\projects\app-b\package.json", "{}");

        host.answer_next_prompt(Some(&["taurus"]));

        let captured: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let cap_ref = Rc::clone(&captured);
        let call_count: Rc<RefCell<usize>> = Rc::new(RefCell::new(0));
        let count_ref = Rc::clone(&call_count);
        host.on_process("powershell", move |_args, stdin| {
            let idx = {
                let mut count = count_ref.borrow_mut();
                let current = *count;
                *count += 1;
                current
            };
            if idx == 0 {
                *cap_ref.borrow_mut() = stdin.map(str::to_owned);
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "C:\\Users\\alice\\.openidea\\workspaces\\taurus\r\n".into(),
                    stderr: String::new(),
                })
            } else {
                Ok(ProcessOutput {
                    status: Some(0),
                    stdout: "6 0\r\n".into(),
                    stderr: String::new(),
                })
            }
        });

        let mut plugin = WorkspacePlugin::default();
        let created = plugin
            .run_command("create-workspace", &host.invocation(), None)
            .unwrap();
        assert_eq!(
            created.as_deref(),
            Some(r"C:\Users\alice\.openidea\workspaces\taurus")
        );
        assert!(host.opened_projects().is_empty());
        assert_eq!(host.refreshed_views(), vec![VIEW_ID]);
        assert_eq!(host.revealed_views(), vec![VIEW_ID]);
        let payload: serde_json::Value =
            serde_json::from_str(captured.borrow().as_deref().expect("powershell json")).unwrap();
        assert_eq!(payload["dir"], "~/.openidea/workspaces/taurus");
        assert!(
            payload["workspace_json"]
                .as_str()
                .unwrap()
                .contains("\"name\": \"taurus\"")
        );
        assert_eq!(payload["links"].as_array().unwrap().len(), 0);
        let manifest: serde_json::Value =
            serde_json::from_str(payload["workspace_json"].as_str().unwrap()).unwrap();
        assert_eq!(manifest["projects"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn windows_create_refreshes_without_duplicate_workspace_rows() {
        let env_home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap();
        let env_read = format!("fs.read:{env_home}");
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:C:\\Users\\alice",
            "fs.read:C:/Users/alice",
            &env_read,
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some(r"C:\Users\alice\.openidea\workspaces\team"));
        let team_manifest = r#"{"version":1,"name":"team","projects":[]}"#;
        let taurus_manifest = r#"{"version":1,"name":"taurus","projects":[]}"#;
        host.add_file(WORKSPACE_FILE, team_manifest);
        for base in [
            r"C:\Users\alice\.openidea\workspaces".to_owned(),
            "C:/Users/alice/.openidea/workspaces".to_owned(),
            format!("{env_home}/.openidea/workspaces"),
        ] {
            for (name, manifest) in [("team", team_manifest), ("taurus", taurus_manifest)] {
                let root = join_path(&base, name);
                host.add_external_file(&join_path(&root, WORKSPACE_FILE), manifest);
            }
        }
        host.answer_next_prompt(Some(&["taurus"]));
        host.on_process("powershell", |_args, stdin| {
            let payload = serde_json::from_str::<serde_json::Value>(stdin.unwrap()).unwrap();
            let stdout = if payload.get("workspace_json").is_some() {
                "C:\\Users\\alice\\.openidea\\workspaces\\taurus\r\n"
            } else {
                "6 0\r\n"
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("create-workspace", &host.invocation(), None)
            .unwrap();
        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        let html = view_html(&view);

        assert_eq!(html.matches(">team</span>").count(), 1);
        assert_eq!(html.matches(">taurus</span>").count(), 1);
    }

    #[test]
    fn settings_changed_wakes_new_windows_workspace_and_is_idempotent() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "events",
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some(r"D:\workspace"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"my-ws","projects":["D:/projects/api","D:/my-wiki"]}"#,
        );
        host.on_process("powershell", |_args, stdin| {
            let payload: serde_json::Value = serde_json::from_str(stdin.unwrap()).unwrap();
            assert_eq!(payload["ws_root"], r"D:\workspace");
            assert_eq!(payload["iso_dir"], "~/.openidea/workspaces/my-ws");
            assert!(
                payload["workspace_json"]
                    .as_str()
                    .unwrap_or("")
                    .contains("\"name\": \"my-ws\"")
            );
            assert_eq!(payload["links"][0]["name"], "api");
            assert_eq!(payload["links"][1]["name"], "my-wiki");
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "C:\\Users\\alice\\.openidea\\workspaces\\my-ws\r\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        // OpenIDEA posts `settings-changed` when a new workspace window opens or becomes trusted.
        plugin.handle_events(
            &[Event::Other {
                kind: "settings-changed".into(),
                data: "[]".into(),
            }],
            &host.invocation(),
        );
        assert_eq!(host.process_runs().len(), 1);
        assert_eq!(
            host.opened_projects(),
            vec![(r"C:\Users\alice\.openidea\workspaces\my-ws".into(), false)]
        );
        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(
            read_terminal_start_directory(&settings).as_deref(),
            Some(r"C:\Users\alice\.openidea\workspaces\my-ws")
        );

        // Repeated `settings-changed` is an O(1) no-op (no loop, no redundant powershell run or open_project).
        plugin.handle_events(
            &[Event::Other {
                kind: "settings-changed".into(),
                data: "[]".into(),
            }],
            &host.invocation(),
        );
        assert_eq!(host.process_runs().len(), 1);
        assert_eq!(host.opened_projects().len(), 1);

        // Show Info reports the workspace name and synced link state.
        let info = plugin
            .run_command("show-info", &host.invocation(), None)
            .unwrap()
            .unwrap();
        assert!(info.contains("Workspace name : my-ws"));
        assert!(
            info.contains(r"Link sync      : synced (C:\Users\alice\.openidea\workspaces\my-ws)")
        );
    }

    #[test]
    fn untrusted_project_stays_quiet_and_syncs_automatically_after_trust() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "events",
            "process:powershell",
            "process:sh",
            "storage",
        ]);
        host.set_project_root(Some(r"D:\workspace"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"my-ws","projects":["D:/projects/api","D:/my-wiki"]}"#,
        );

        let trusted = Rc::new(RefCell::new(false));
        let trusted_ref = Rc::clone(&trusted);
        let sh_called = Rc::new(RefCell::new(false));
        let sh_ref = Rc::clone(&sh_called);
        host.on_process("powershell", move |_args, _stdin| {
            if !*trusted_ref.borrow() {
                return Err(Error::Denied(
                    "project is not trusted for process execution".into(),
                ));
            }
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "C:\\Users\\alice\\.openidea\\workspaces\\my-ws\r\n".into(),
                stderr: String::new(),
            })
        });
        host.on_process("sh", move |_args, _stdin| {
            *sh_ref.borrow_mut() = true;
            Ok(ProcessOutput {
                status: Some(0),
                stdout: String::new(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin.handle_events(
            &[Event::Other {
                kind: "settings-changed".into(),
                data: "[]".into(),
            }],
            &host.invocation(),
        );

        // Must NOT warn about `process:powershell`, must NOT fall back to `sh`, and must NOT poison hint flag.
        assert!(host.notifications().is_empty());
        assert!(!*sh_called.borrow());
        assert!(!plugin.shell_permission_hint_shown);
        assert_eq!(host.process_runs().len(), 1);
        let view = plugin.render(VIEW_ID, None, &host.invocation()).unwrap();
        assert!(
            view.status
                .as_deref()
                .unwrap_or("")
                .contains("trust this project")
        );
        assert_eq!(host.process_runs().len(), 2);
        assert!(host.notifications().is_empty());
        assert!(!*sh_called.borrow());

        // Now user clicks Trust Project -> follow-up timer / settings-changed syncs immediately.
        *trusted.borrow_mut() = true;
        plugin.handle_events(
            &[Event::Timer(TRUST_RETRY_TIMER_ID.into())],
            &host.invocation(),
        );
        assert_eq!(host.process_runs().len(), 3);
        let settings = host
            .invocation()
            .project()
            .unwrap()
            .read_file(SETTINGS_FILE)
            .unwrap();
        assert_eq!(
            read_terminal_start_directory(&settings).as_deref(),
            Some(r"C:\Users\alice\.openidea\workspaces\my-ws")
        );
    }

    #[test]
    fn project_closed_invalidates_cache_and_open_permissions_succeeds() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "events",
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some(r"D:\workspace"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"my-ws","projects":["D:/projects/api"]}"#,
        );
        host.on_process("powershell", |_args, _stdin| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "C:\\Users\\alice\\.openidea\\workspaces\\my-ws\r\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin.handle_events(
            &[Event::FileOpened(r"D:\projects\api\README.md".into())],
            &host.invocation(),
        );
        assert_eq!(host.process_runs().len(), 1);

        // Same-window project switch closes old root and fires follow-up timer.
        plugin.handle_events(
            &[Event::ProjectClosed(r"D:\workspace".into())],
            &host.invocation(),
        );
        plugin.handle_events(&[Event::Timer(SYNC_TIMER_ID.into())], &host.invocation());
        assert_eq!(host.process_runs().len(), 2);

        // Open Permissions action command executes cleanly.
        plugin
            .run_command("open-permissions", &host.invocation(), None)
            .unwrap();
    }

    #[test]
    fn manual_switch_mode_notifies_and_switch_command_opens_named_workspace() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "events",
            "process:powershell",
            "storage",
        ]);
        host.set_setting("autoSwitchNamedWorkspace", "false");
        host.set_project_root(Some(r"D:\workspace"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"my-ws","projects":["D:/projects/api","D:/my-wiki"]}"#,
        );
        host.on_process("powershell", |_args, _stdin| {
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "C:\\Users\\alice\\.openidea\\workspaces\\my-ws\r\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin.handle_events(
            &[Event::Other {
                kind: "settings-changed".into(),
                data: "[]".into(),
            }],
            &host.invocation(),
        );
        assert!(host.opened_projects().is_empty());
        assert!(
            host.notifications()
                .iter()
                .any(|n| n.body.contains("Switch to this workspace folder"))
        );

        let switched = plugin
            .run_command("switch-named-workspace", &host.invocation(), None)
            .unwrap();
        assert_eq!(
            switched.as_deref(),
            Some(r"C:\Users\alice\.openidea\workspaces\my-ws")
        );
        assert_eq!(
            host.opened_projects(),
            vec![(r"C:\Users\alice\.openidea\workspaces\my-ws".into(), false)]
        );
    }

    #[test]
    fn already_named_container_workspace_skips_materialization_and_switch() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "events",
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some(r"C:\Users\alice\.openidea\workspaces\my-ws"));
        host.add_file(
            WORKSPACE_FILE,
            r#"{"version":1,"name":"my-ws","projects":["D:/projects/api","D:/my-wiki"]}"#,
        );
        host.on_process("powershell", |_args, stdin| {
            let payload: serde_json::Value = serde_json::from_str(stdin.unwrap()).unwrap();
            assert_eq!(
                payload["ws_root"],
                r"C:\Users\alice\.openidea\workspaces\my-ws"
            );
            assert_eq!(
                payload["iso_dir"],
                r"C:\Users\alice\.openidea\workspaces\my-ws"
            );
            assert_eq!(payload["workspace_json"], "");
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "C:\\Users\\alice\\.openidea\\workspaces\\my-ws\r\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin.handle_events(
            &[Event::Other {
                kind: "settings-changed".into(),
                data: "[]".into(),
            }],
            &host.invocation(),
        );
        assert_eq!(host.process_runs().len(), 1);
        assert!(host.opened_projects().is_empty());
    }

    #[test]
    fn top_level_workspace_indices_filters_mounted_member_roots() {
        let items = vec![
            (r"D:\my-wiki".to_owned(), NativeMode::Single),
            (r"D:\projects\api".to_owned(), NativeMode::Single),
            (
                r"D:\workspace".to_owned(),
                NativeMode::Container {
                    name: "my-ws".into(),
                    members: vec!["D:/projects/api".into(), "D:/my-wiki".into()],
                },
            ),
            (r"D:\standalone-other".to_owned(), NativeMode::Single),
        ];
        assert_eq!(top_level_workspace_indices(&items), vec![2, 3]);

        let attached = vec![
            (
                r"D:\repos\app-a".to_owned(),
                NativeMode::Attached {
                    name: "app-a".into(),
                    members: vec!["D:/repos/app-a".into(), "D:/repos/app-b".into()],
                },
            ),
            (r"D:\repos\app-b".to_owned(), NativeMode::Single),
        ];
        assert_eq!(top_level_workspace_indices(&attached), vec![0]);
    }

    #[test]
    fn create_workspace_auto_scaffolds_agents_md_by_default_and_respects_setting_off() {
        let host = setup_workspace_host().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:/Users/alice",
            "process:sh",
            "storage",
        ]);
        host.answer_next_prompt(Some(&["taurus"]));

        let calls: Rc<RefCell<Vec<(Vec<String>, Option<String>)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let calls_ref = Rc::clone(&calls);
        host.on_process("sh", move |args, stdin| {
            let idx = calls_ref.borrow().len();
            calls_ref
                .borrow_mut()
                .push((args.to_vec(), stdin.map(str::to_owned)));
            let stdout = if idx == 0 {
                "/Users/alice/.openidea/workspaces/taurus\n"
            } else {
                "6 0\n"
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("create-workspace", &host.invocation(), None)
            .unwrap();
        {
            let recorded = calls.borrow();
            assert_eq!(recorded.len(), 2, "expected create + agents scaffold calls");
            assert_eq!(recorded[1].0[3], "/Users/alice/.openidea/workspaces/taurus");
            assert!(
                recorded[1]
                    .1
                    .as_deref()
                    .unwrap_or("")
                    .contains("# taurus — Workspace Agent Guide")
            );
        }

        // Setting autoScaffoldAgentsMd = false disables auto-generation on create.
        calls.borrow_mut().clear();
        host.set_setting("autoScaffoldAgentsMd", "false");
        host.answer_next_prompt(Some(&["plain"]));
        plugin
            .run_command("create-workspace", &host.invocation(), None)
            .unwrap();
        assert_eq!(calls.borrow().len(), 1);
    }

    #[test]
    fn scaffold_agents_context_menu_and_command_initialize_existing_workspace() {
        let host = setup_managed_workspace_host();
        let captured: Rc<RefCell<Vec<(Vec<String>, Option<String>)>>> =
            Rc::new(RefCell::new(Vec::new()));
        let cap_ref = Rc::clone(&captured);
        host.on_process("sh", move |args, stdin| {
            cap_ref
                .borrow_mut()
                .push((args.to_vec(), stdin.map(str::to_owned)));
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "1 5\n".into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .handle(
                VIEW_ID,
                ViewEvent::Message(
                    r#"{"action":"scaffold","key":"root:/Users/alice/workspaces/team"}"#.into(),
                ),
                &host.invocation(),
            )
            .unwrap();
        {
            let recorded = captured.borrow();
            assert_eq!(recorded.len(), 1);
            assert_eq!(recorded[0].0[3], "/Users/alice/workspaces/team");
            assert!(
                recorded[0]
                    .1
                    .as_deref()
                    .unwrap_or("")
                    .contains("# team — Workspace Agent Guide")
            );
        }

        // Also callable directly via command ID with an explicit target key.
        let result = plugin
            .run_command(
                "scaffold-agents",
                &host.invocation(),
                Some("root:/Users/alice/workspaces/team"),
            )
            .unwrap();
        assert_eq!(result.as_deref(), Some("/Users/alice/workspaces/team"));
        assert_eq!(captured.borrow().len(), 2);
    }

    #[test]
    fn windows_create_workspace_auto_scaffolds_via_powershell() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "project.write",
            "ide.commands",
            "fs.read:C:\\Users\\alice",
            "process:powershell",
            "storage",
        ]);
        host.set_project_root(Some(r"C:\Users\alice\projects\app-a"));
        host.add_external_file(r"C:\Users\alice\projects\.openidea-workspace", "");
        host.answer_next_prompt(Some(&["taurus"]));

        let calls: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let calls_ref = Rc::clone(&calls);
        host.on_process("powershell", move |_args, stdin| {
            let idx = calls_ref.borrow().len();
            calls_ref
                .borrow_mut()
                .push(stdin.unwrap_or_default().to_owned());
            let stdout = if idx == 0 {
                "C:\\Users\\alice\\.openidea\\workspaces\\taurus\r\n"
            } else {
                "6 0\r\n"
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: stdout.into(),
                stderr: String::new(),
            })
        });

        let mut plugin = WorkspacePlugin::default();
        plugin
            .run_command("create-workspace", &host.invocation(), None)
            .unwrap();
        let recorded = calls.borrow();
        assert_eq!(recorded.len(), 2);
        let scaffold_payload: serde_json::Value = serde_json::from_str(&recorded[1]).unwrap();
        assert_eq!(
            scaffold_payload["dir"],
            r"C:\Users\alice\.openidea\workspaces\taurus"
        );
        assert_eq!(scaffold_payload["files"].as_array().unwrap().len(), 6);
    }
}
