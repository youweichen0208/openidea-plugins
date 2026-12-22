//! Pure logic for projecting a workspace's exact member projects into a clean directory of
//! symlinks so terminal sessions (`ls`, scripts, coding agents) see ONLY the workspace's
//! projects and display the workspace name in the shell prompt.
//!
//! Safety guarantees:
//! - Inside `sh`, standalone detection inspects `ws_root` directly (zero `fs.read:~/` dependency)
//!   and ONLY writes symlinks into `ws_root` when it contains no real non-hidden files or dirs.
//! - If `ws_root` is a shared folder (like `~/projects`), `ws_root` is never modified; symlinks
//!   are synced exclusively into `~/.openidea/workspaces/<name>`.
//! - If `ws_root` is standalone but has a generic folder name (like `~/workspace` for `taurusdb`),
//!   symlinks are synced into BOTH `ws_root` (so an already-open built-in terminal immediately sees
//!   the projects on `ls`) AND `~/.openidea/workspaces/<name>` (so `⌥⇧⌘T` and future built-in
//!   terminals start with the `<name>` prompt).
//! - All paths are passed to POSIX `sh` strictly as positional arguments (never interpolated into
//!   code); only stale symlinks (`[ -L ]`) are removed and real files/directories are never touched.

use crate::native_ws::NativeMode;
use crate::root::{basename, join_path, normalize_path, parent_dir};
use std::collections::BTreeMap;

/// Default base directory for projected/created workspaces (no spaces on macOS/Linux).
pub const DEFAULT_WORKSPACES_BASE: &str = "~/.openidea/workspaces";

/// Controls when the plugin projects workspace members into an isolated symlink directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsolatedMode {
    /// Use an isolated symlink directory when in a native Workspace (Container or Attached)
    /// or when the user has manually added projects; otherwise open the physical parent root.
    Auto,
    /// Always project the current workspace projects into an isolated symlink directory.
    Always,
    /// Disabled: always open the physical workspace root directory directly.
    Off,
}

impl IsolatedMode {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("always") => Self::Always,
            Some("off") => Self::Off,
            _ => Self::Auto,
        }
    }
}

/// Planned symlink projection for a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectionPlan {
    /// Container Workspace root to also sync in-place if (and only if) it is standalone
    /// (contains no real non-hidden files/directories). `None` when not a Container Workspace.
    pub container_root: Option<String>,
    /// Target directory named strictly after the workspace (may start with `~/`, expanded by `sh`).
    pub dir: String,
    /// Ordered `(link_name, target_absolute_path)` pairs.
    pub links: Vec<(String, String)>,
}

/// Static POSIX `sh` script that:
/// 1. Expands a leading `~/` in `iso_dir` on the project host;
/// 2. If `ws_root` is non-empty and contains no real non-hidden files/dirs (standalone folder),
///    syncs project symlinks into `ws_root` in-place;
/// 3. If `ws_root` is not standalone OR differs from `iso_dir`, also syncs `iso_dir`;
/// 4. Prints the resolved absolute target directory path (`iso_dir`, or `ws_root` when equal).
///
/// Positional arguments: `<ws_root_or_empty> <iso_dir> <name1> <target1> <name2> <target2> ...`
pub const SYNC_SCRIPT: &str = r#"set -eu
sync_dir() {
  d="$1"
  shift
  mkdir -p -- "$d"
  for existing in "$d"/*; do
    [ -L "$existing" ] || continue
    base="${existing##*/}"
    keep=0
    i=1
    while [ "$i" -le "$#" ]; do
      eval "cand=\${$i}"
      if [ "$cand" = "$base" ]; then
        keep=1
        break
      fi
      i=$((i + 2))
    done
    [ "$keep" -eq 1 ] || rm -- "$existing"
  done
  while [ "$#" -ge 2 ]; do
    name="$1"
    target="$2"
    shift 2
    dest="$d/$name"
    if [ -e "$dest" ] && [ ! -L "$dest" ]; then
      continue
    fi
    ln -sfn -- "$target" "$dest"
  done
}
ws_root="$1"
iso_dir="$2"
shift 2
case "$iso_dir" in
  "~") iso_dir="$HOME" ;;
  "~/"*) iso_dir="$HOME/${iso_dir#~/}" ;;
esac
in_place=0
if [ -n "$ws_root" ] && [ -d "$ws_root" ]; then
  standalone=1
  for entry in "$ws_root"/*; do
    [ -e "$entry" ] || [ -L "$entry" ] || continue
    [ -L "$entry" ] && continue
    standalone=0
    break
  done
  if [ "$standalone" -eq 1 ]; then
    sync_dir "$ws_root" "$@"
    in_place=1
  fi
fi
if [ "$in_place" -eq 0 ] || [ "$ws_root" != "$iso_dir" ]; then
  sync_dir "$iso_dir" "$@"
  printf '%s\n' "$iso_dir"
else
  printf '%s\n' "$ws_root"
fi"#;

/// Static POSIX `sh` script that creates a standalone OpenIDEA Container Workspace directory
/// (named after the workspace), writes `.openidea/workspace.json` from stdin, syncs symlinks
/// for all member projects, and prints the resolved absolute directory path to stdout.
/// Positional arguments: `<dir> <name1> <target1> <name2> <target2> ...`
pub const CREATE_WORKSPACE_SCRIPT: &str = r#"set -eu
dir="$1"
shift
case "$dir" in
  "~") dir="$HOME" ;;
  "~/"*) dir="$HOME/${dir#~/}" ;;
esac
mkdir -p -- "$dir/.openidea"
cat > "$dir/.openidea/workspace.json"
for existing in "$dir"/*; do
  [ -L "$existing" ] || continue
  base="${existing##*/}"
  keep=0
  i=1
  while [ "$i" -le "$#" ]; do
    eval "cand=\${$i}"
    if [ "$cand" = "$base" ]; then
      keep=1
      break
    fi
    i=$((i + 2))
  done
  [ "$keep" -eq 1 ] || rm -- "$existing"
done
while [ "$#" -ge 2 ]; do
  name="$1"
  target="$2"
  shift 2
  dest="$dir/$name"
  if [ -e "$dest" ] && [ ! -L "$dest" ]; then
    continue
  fi
  ln -sfn -- "$target" "$dest"
done
printf '%s\n' "$dir""#;

/// Produces a clean directory name from a workspace name (safe across macOS/Linux).
pub fn sanitize_slug(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches(['-', '.']);
    if trimmed.is_empty() {
        "workspace".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Assigns clean, collision-free symlink names for `paths`.
/// When two projects share the same folder name (e.g. `/a/api` and `/b/api`), prefixes them
/// with their parent directory name (`a-api`, `b-api`), falling back to a numeric suffix.
pub fn assign_link_names(paths: &[String]) -> Vec<(String, String)> {
    let mut norm_paths: Vec<String> = Vec::with_capacity(paths.len());
    for p in paths {
        let n = normalize_path(p).to_owned();
        if !n.is_empty() && !norm_paths.contains(&n) {
            norm_paths.push(n);
        }
    }

    let mut base_counts: BTreeMap<String, usize> = BTreeMap::new();
    for p in &norm_paths {
        let base = sanitize_link_name(basename(p));
        *base_counts.entry(base).or_default() += 1;
    }

    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::with_capacity(norm_paths.len());

    for path in norm_paths {
        let base = sanitize_link_name(basename(&path));
        let candidate = if base_counts.get(&base).copied().unwrap_or(0) > 1 {
            if let Some(parent) = parent_dir(&path) {
                let p_name = sanitize_link_name(basename(parent));
                if !p_name.is_empty() && p_name != "/" {
                    format!("{p_name}-{base}")
                } else {
                    base
                }
            } else {
                base
            }
        } else {
            base
        };

        let count = used.entry(candidate.clone()).or_default();
        *count += 1;
        let final_name = if *count == 1 {
            candidate
        } else {
            format!("{candidate}-{}", *count)
        };
        out.push((final_name, path));
    }

    out
}

fn sanitize_link_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|&c| c != '/' && c != '\\' && c != '\0')
        .collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() {
        "project".to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// Computes the symlink projection plan for the current workspace, or `None` if the raw
/// physical workspace root should be opened directly.
pub fn plan_projection(
    mode: IsolatedMode,
    native: &NativeMode,
    workspace_root: &str,
    member_paths: &[String],
    has_manual_added: bool,
    isolated_base_dir: &str,
) -> Option<ProjectionPlan> {
    if mode == IsolatedMode::Off || member_paths.is_empty() {
        return None;
    }

    let should_isolate = match mode {
        IsolatedMode::Always => true,
        IsolatedMode::Off => false,
        IsolatedMode::Auto => !matches!(native, NativeMode::Single) || has_manual_added,
    };
    if !should_isolate {
        return None;
    }

    let links = assign_link_names(member_paths);
    if links.is_empty() {
        return None;
    }

    let raw_name = match native {
        NativeMode::Container { name, .. } if !name.is_empty() => name.as_str(),
        NativeMode::Attached { name, .. } if !name.is_empty() => name.as_str(),
        _ => basename(workspace_root),
    };
    let slug = sanitize_slug(raw_name);
    let norm_root = normalize_path(workspace_root).to_owned();

    let container_root = native.is_container().then_some(norm_root.clone());

    // If the Container Workspace's folder name ALREADY matches the workspace slug
    // (e.g. ~/workspaces/taurus for "taurus"), target that folder directly when standalone;
    // otherwise project under `<isolated_base_dir>/<slug>` (e.g. ~/.openidea/workspaces/taurusdb)
    // while still syncing `container_root` in-place if `container_root` is standalone!
    let dir = if native.is_container() && sanitize_slug(basename(&norm_root)).eq_ignore_ascii_case(&slug) {
        norm_root
    } else {
        join_path(normalize_path(isolated_base_dir), &slug)
    };

    Some(ProjectionPlan {
        container_root,
        dir,
        links,
    })
}

/// Builds a deterministic fingerprint string so repeated lifecycle events can skip
/// redundant `sh` invocations when the workspace members and target have not changed.
pub fn fingerprint(plan: &ProjectionPlan) -> String {
    let mut out = String::new();
    if let Some(c) = &plan.container_root {
        out.push_str(c);
    }
    out.push('|');
    out.push_str(&plan.dir);
    for (name, target) in &plan.links {
        out.push('|');
        out.push_str(name);
        out.push('=');
        out.push_str(target);
    }
    out
}

/// Builds the argument vector for `project.run_process("sh", &args, None)` to sync symlinks.
pub fn sync_command_args(plan: &ProjectionPlan) -> Vec<String> {
    let mut args = Vec::with_capacity(5 + plan.links.len() * 2);
    args.push("-c".into());
    args.push(SYNC_SCRIPT.into());
    args.push("_".into());
    args.push(plan.container_root.clone().unwrap_or_default());
    args.push(plan.dir.clone());
    for (name, target) in &plan.links {
        args.push(name.clone());
        args.push(target.clone());
    }
    args
}

/// Builds the argument vector for `project.run_process("sh", &args, Some(&workspace_json))`
/// to create a new standalone workspace directory with `.openidea/workspace.json` and symlinks.
pub fn create_workspace_command_args(dir: &str, links: &[(String, String)]) -> Vec<String> {
    let mut args = Vec::with_capacity(4 + links.len() * 2);
    args.push("-c".into());
    args.push(CREATE_WORKSPACE_SCRIPT.into());
    args.push("_".into());
    args.push(dir.to_owned());
    for (name, target) in links {
        args.push(name.clone());
        args.push(target.clone());
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_with_matching_folder_name_targets_same_dir() {
        let native = NativeMode::Container {
            name: "taurus".into(),
            members: vec!["/Users/alice/projects/blog".into(), "/Users/alice/projects/skillset".into()],
        };
        let plan = plan_projection(
            IsolatedMode::Auto,
            &native,
            "/Users/alice/workspaces/taurus",
            native.members(),
            false,
            DEFAULT_WORKSPACES_BASE,
        )
        .unwrap();

        assert_eq!(plan.container_root.as_deref(), Some("/Users/alice/workspaces/taurus"));
        assert_eq!(plan.dir, "/Users/alice/workspaces/taurus");
        assert_eq!(
            plan.links,
            vec![
                ("blog".into(), "/Users/alice/projects/blog".into()),
                ("skillset".into(), "/Users/alice/projects/skillset".into()),
            ]
        );
    }

    #[test]
    fn container_in_generic_or_shared_folder_passes_both_root_and_named_dir() {
        let native = NativeMode::Container {
            name: "taurusdb".into(),
            members: vec!["/Users/alice/projects/huawei-ppt-test".into(), "/Users/alice/projects/pi-harness".into()],
        };
        let plan = plan_projection(
            IsolatedMode::Auto,
            &native,
            "/Users/alice/workspace",
            native.members(),
            false,
            DEFAULT_WORKSPACES_BASE,
        )
        .unwrap();

        // container_root is passed so sh syncs /Users/alice/workspace in-place if standalone,
        // AND dir targets ~/.openidea/workspaces/taurusdb so the prompt shows `taurusdb`.
        assert_eq!(plan.container_root.as_deref(), Some("/Users/alice/workspace"));
        assert_eq!(plan.dir, "~/.openidea/workspaces/taurusdb");

        let args = sync_command_args(&plan);
        assert_eq!(args[0], "-c");
        assert_eq!(args[2], "_");
        assert_eq!(args[3], "/Users/alice/workspace");
        assert_eq!(args[4], "~/.openidea/workspaces/taurusdb");
        assert_eq!(args[5], "huawei-ppt-test");
        assert_eq!(args[6], "/Users/alice/projects/huawei-ppt-test");
    }

    #[test]
    fn single_project_without_added_skips_in_auto_mode_but_projects_in_always_mode() {
        let members = vec!["/Users/alice/projects/app-a".into()];
        assert!(
            plan_projection(
                IsolatedMode::Auto,
                &NativeMode::Single,
                "/Users/alice/projects",
                &members,
                false,
                DEFAULT_WORKSPACES_BASE,
            )
            .is_none()
        );
        let plan = plan_projection(
            IsolatedMode::Always,
            &NativeMode::Single,
            "/Users/alice/projects",
            &members,
            false,
            DEFAULT_WORKSPACES_BASE,
        )
        .unwrap();
        assert_eq!(plan.container_root, None);
        assert_eq!(plan.dir, "~/.openidea/workspaces/projects");
    }

    #[test]
    fn disambiguates_duplicate_project_basenames() {
        let links = assign_link_names(&[
            "/work/team-a/api".into(),
            "/work/team-b/api".into(),
            "/work/team-a/web".into(),
        ]);
        assert_eq!(
            links,
            vec![
                ("team-a-api".into(), "/work/team-a/api".into()),
                ("team-b-api".into(), "/work/team-b/api".into()),
                ("web".into(), "/work/team-a/web".into()),
            ]
        );
    }
}
