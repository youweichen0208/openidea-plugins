//! Pure logic for projecting a workspace's exact member projects into a clean directory of
//! symlinks (POSIX) or NTFS directory junctions (Windows) so terminal sessions (`ls`, scripts,
//! coding agents) see ONLY the workspace's projects and display the workspace name in the prompt.
//!
//! Safety guarantees:
//! - Standalone detection inspects `ws_root` directly (zero `fs.read:~/` dependency)
//!   and ONLY writes links into `ws_root` when it contains no real non-hidden files or dirs.
//! - If `ws_root` is a shared folder (like `~/projects`), `ws_root` is never modified; links
//!   are synced exclusively into `~/.openidea/workspaces/<name>`.
//! - If `ws_root` is standalone but has a generic folder name (like `~/workspace` for `taurusdb`),
//!   links are synced into BOTH `ws_root` (so an already-open built-in terminal immediately sees
//!   the projects on `ls`) AND `~/.openidea/workspaces/<name>` (so `⌥⇧⌘T` / `Ctrl+Alt+Shift+T`
//!   and future built-in terminals start with the `<name>` prompt).
//! - On POSIX, all paths are passed to `sh` strictly as positional arguments; only stale symlinks
//!   (`[ -L ]`) are removed and real files/directories are never touched.
//! - On Windows, all paths are passed to PowerShell strictly via UTF-8 JSON on stdin (no shell
//!   interpolation); junctions are created with `New-Item -ItemType Junction` (no admin rights
//!   needed) and removed with `[System.IO.Directory]::Delete($path, $false)` after verifying
//!   `FileAttributes::ReparsePoint` so real files/directories are never touched.

use crate::native_ws::NativeMode;
use crate::root::{basename, is_windows_path, join_path, normalize_path, parent_dir, paths_equal};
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
    /// Optional `.openidea/workspace.json` content materialized inside `dir` when `dir` is a
    /// named isolated workspace copy whose physical Container folder had a different name
    /// (e.g. `D:\workspace` named `"my-ws"` → `~/.openidea/workspaces/my-ws`).
    pub workspace_json: Option<String>,
}

/// Static POSIX `sh` script (also resilient under Git Bash / MSYS2 / Cygwin on Windows) that:
/// 1. Expands a leading `~/` in `iso_dir` on the project host;
/// 2. If `ws_root` is non-empty and contains no real non-hidden files/dirs (standalone folder),
///    syncs project symlinks (or NTFS junctions on MSYS/Git Bash) into `ws_root` in-place;
/// 3. If `ws_root` is not standalone OR differs from `iso_dir`, also syncs `iso_dir`;
/// 4. Prints the resolved absolute target directory path (native Windows path on MSYS/Git Bash).
///
/// Positional arguments: `<ws_root_or_empty> <iso_dir> <name1> <target1> <name2> <target2> ...`
pub const SYNC_SCRIPT: &str = r#"set -eu
is_win=0
case "$(uname -s 2>/dev/null || true)" in
  MINGW*|MSYS*|CYGWIN*) is_win=1 ;;
esac
to_win() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -w -- "$1" | tr -d '\r'
  else
    printf '%s\n' "$1"
  fi
}
norm_cmp() {
  if [ "$is_win" -eq 1 ]; then
    to_win "$1" | tr '[:upper:]' '[:lower:]' | sed 's/[\\/]*$//'
  else
    printf '%s\n' "${1%/}"
  fi
}
remove_link() {
  if [ "$is_win" -eq 1 ]; then
    wp="$(to_win "$1")"
    MSYS_NO_PATHCONV=1 cmd.exe /c rmdir "$wp" >/dev/null 2>&1 || rm -f -- "$1"
  else
    rm -- "$1"
  fi
}
make_link() {
  if [ "$is_win" -eq 1 ]; then
    [ -d "$1" ] || return 0
    if [ -L "$2" ]; then
      remove_link "$2"
    fi
    wt="$(to_win "$1")"
    wd="$(to_win "$2")"
    MSYS_NO_PATHCONV=1 cmd.exe /c mklink /J "$wd" "$wt" >/dev/null
  else
    ln -sfn -- "$1" "$2"
  fi
}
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
    [ "$keep" -eq 1 ] || remove_link "$existing"
  done
  while [ "$#" -ge 2 ]; do
    name="$1"
    target="$2"
    shift 2
    dest="$d/$name"
    if [ -e "$dest" ] && [ ! -L "$dest" ]; then
      continue
    fi
    make_link "$target" "$dest"
  done
}
ws_root="$1"
iso_dir="$2"
shift 2
ws_json="$(cat 2>/dev/null || true)"
case "$iso_dir" in
  "~") iso_dir="$HOME" ;;
  "~/"*) iso_dir="$HOME/${iso_dir#\~/}" ;;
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
same_dir=0
if [ -n "$ws_root" ] && [ "$(norm_cmp "$ws_root")" = "$(norm_cmp "$iso_dir")" ]; then
  same_dir=1
fi
if [ "$in_place" -eq 0 ] || [ "$same_dir" -eq 0 ]; then
  sync_dir "$iso_dir" "$@"
  if [ -n "$ws_json" ]; then
    mkdir -p -- "$iso_dir/.openidea"
    ws_file="$iso_dir/.openidea/workspace.json"
    cur_json="$(cat -- "$ws_file" 2>/dev/null || true)"
    if [ "$cur_json" != "$ws_json" ]; then
      printf '%s\n' "$ws_json" > "$ws_file"
    fi
  fi
  out_dir="$iso_dir"
else
  out_dir="$ws_root"
fi
if [ "$is_win" -eq 1 ]; then
  to_win "$out_dir"
else
  printf '%s\n' "$out_dir"
fi"#;

/// Static POSIX `sh` script (also resilient under Git Bash / MSYS2 / Cygwin on Windows) that
/// creates a standalone OpenIDEA Container Workspace directory (named after the workspace),
/// writes `.openidea/workspace.json` from stdin, syncs links for all member projects, and prints
/// the resolved absolute directory path to stdout.
/// Positional arguments: `<dir> <name1> <target1> <name2> <target2> ...`
pub const CREATE_WORKSPACE_SCRIPT: &str = r#"set -eu
is_win=0
case "$(uname -s 2>/dev/null || true)" in
  MINGW*|MSYS*|CYGWIN*) is_win=1 ;;
esac
to_win() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -w -- "$1" | tr -d '\r'
  else
    printf '%s\n' "$1"
  fi
}
remove_link() {
  if [ "$is_win" -eq 1 ]; then
    wp="$(to_win "$1")"
    MSYS_NO_PATHCONV=1 cmd.exe /c rmdir "$wp" >/dev/null 2>&1 || rm -f -- "$1"
  else
    rm -- "$1"
  fi
}
make_link() {
  if [ "$is_win" -eq 1 ]; then
    [ -d "$1" ] || return 0
    if [ -L "$2" ]; then
      remove_link "$2"
    fi
    wt="$(to_win "$1")"
    wd="$(to_win "$2")"
    MSYS_NO_PATHCONV=1 cmd.exe /c mklink /J "$wd" "$wt" >/dev/null
  else
    ln -sfn -- "$1" "$2"
  fi
}
dir="$1"
shift
case "$dir" in
  "~") dir="$HOME" ;;
  "~/"*) dir="$HOME/${dir#\~/}" ;;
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
  [ "$keep" -eq 1 ] || remove_link "$existing"
done
while [ "$#" -ge 2 ]; do
  name="$1"
  target="$2"
  shift 2
  dest="$dir/$name"
  if [ -e "$dest" ] && [ ! -L "$dest" ]; then
    continue
  fi
  make_link "$target" "$dest"
done
if [ "$is_win" -eq 1 ]; then
  to_win "$dir"
else
  printf '%s\n' "$dir"
fi"#;

/// Static Windows PowerShell script that reads UTF-8 JSON from stdin
/// (`{ ws_root, iso_dir, workspace_json, links: [{ name, target }] }`), syncs NTFS directory
/// junctions (without requiring administrator privileges or Developer Mode), optionally writes
/// `<iso_dir>\.openidea\workspace.json` (UTF-8 without BOM) so `<iso_dir>` is a directly openable
/// OpenIDEA Container Workspace, and prints the resolved native Windows path as UTF-8 to stdout.
pub const SYNC_PS_SCRIPT: &str = r#"$ErrorActionPreference='Stop'
$u=New-Object System.Text.UTF8Encoding($false)
$sr=New-Object System.IO.StreamReader([Console]::OpenStandardInput(),$u)
$p=ConvertFrom-Json -InputObject $sr.ReadToEnd()
$sr.Dispose()
function Ws-Resolve([string]$s){
  if([string]::IsNullOrEmpty($s)){return ''}
  if($s -match '^[\\/]{2}\?[\\/]([A-Za-z]:.*)$'){$s=$Matches[1]}
  $h=$env:USERPROFILE;if([string]::IsNullOrEmpty($h)){$h=$HOME}
  if($s -eq '~'){$s=$h}elseif($s.StartsWith('~/') -or $s.StartsWith('~\')){$s=Join-Path $h ($s.Substring(2))}
  $s=$s.Replace('/','\');if($s.Length -gt 3){$s=$s.TrimEnd('\')};return $s
}
function Ws-IsReparse([System.IO.FileSystemInfo]$i){return (($i.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0)}
function Ws-DelLink([System.IO.FileSystemInfo]$i){
  if(-not(Ws-IsReparse $i)){return}
  if(($i.Attributes -band [System.IO.FileAttributes]::Directory) -ne 0){[System.IO.Directory]::Delete($i.FullName,$false)}else{[System.IO.File]::Delete($i.FullName)}
}
function Ws-Target([System.IO.FileSystemInfo]$i){
  try{$t=@((Get-Item -LiteralPath $i.FullName -Force -ErrorAction Stop).Target)[0];if([string]::IsNullOrEmpty($t)){return ''};if($t.StartsWith('\??\')){$t=$t.Substring(4)};return(Ws-Resolve $t)}catch{return ''}
}
function Ws-SyncDir([string]$d,$ls){
  [void][System.IO.Directory]::CreateDirectory($d)
  $w=@{};foreach($l in @($ls)){if($null -ne $l -and -not[string]::IsNullOrEmpty($l.name)){$w[$l.name.ToLowerInvariant()]=$true}}
  $m=@{};foreach($e in (New-Object System.IO.DirectoryInfo($d)).GetFileSystemInfos()){
    if($e.Name.StartsWith('.')){continue}
    $k=$e.Name.ToLowerInvariant()
    if((Ws-IsReparse $e) -and (-not $w.ContainsKey($k))){Ws-DelLink $e}else{$m[$k]=$e}
  }
  foreach($l in @($ls)){
    if($null -eq $l -or [string]::IsNullOrEmpty($l.name) -or [string]::IsNullOrEmpty($l.target)){continue}
    $t=Ws-Resolve $l.target;if(-not[System.IO.Directory]::Exists($t)){continue}
    $k=$l.name.ToLowerInvariant()
    if($m.ContainsKey($k)){
      $o=$m[$k];if(-not(Ws-IsReparse $o)){continue}
      $ct=Ws-Target $o;if(($o.Name -ceq $l.name) -and (-not[string]::IsNullOrEmpty($ct)) -and ($ct -ieq $t)){continue}
      Ws-DelLink $o
    }
    [void](New-Item -ItemType Junction -Path $d -Name $l.name -Target $t)
  }
}
$ws=Ws-Resolve([string]$p.ws_root);$iso=Ws-Resolve([string]$p.iso_dir);$ip=$false
if(-not[string]::IsNullOrEmpty($ws) -and [System.IO.Directory]::Exists($ws)){
  $st=$true
  foreach($e in (New-Object System.IO.DirectoryInfo($ws)).GetFileSystemInfos()){
    if($e.Name.StartsWith('.') -or (Ws-IsReparse $e)){continue}
    $st=$false;break
  }
  if($st){Ws-SyncDir $ws $p.links;$ip=$true}
}
if((-not $ip) -or ($ws -ine $iso)){
  Ws-SyncDir $iso $p.links
  $wj=[string]$p.workspace_json
  if(-not[string]::IsNullOrEmpty($wj)){
    $md=Join-Path $iso '.openidea';[void][System.IO.Directory]::CreateDirectory($md)
    $wf=Join-Path $md 'workspace.json'
    $cur=if([System.IO.File]::Exists($wf)){[System.IO.File]::ReadAllText($wf,$u)}else{''}
    if($cur -cne $wj){[System.IO.File]::WriteAllText($wf,$wj,$u)}
  }
  $out=$iso
}else{$out=$ws}
$sw=New-Object System.IO.StreamWriter([Console]::OpenStandardOutput(),$u);$sw.WriteLine($out);$sw.Flush()"#;

/// Static Windows PowerShell script that reads UTF-8 JSON from stdin
/// (`{ dir, workspace_json, links: [{ name, target }] }`), creates `<dir>\.openidea\workspace.json`
/// (UTF-8 without BOM), syncs NTFS directory junctions for all member projects, and prints the
/// resolved native Windows directory path as UTF-8 to stdout.
pub const CREATE_WORKSPACE_PS_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
$utf8 = New-Object System.Text.UTF8Encoding($false)
$sr = New-Object System.IO.StreamReader([Console]::OpenStandardInput(), $utf8)
$raw = $sr.ReadToEnd()
$sr.Dispose()
$payload = ConvertFrom-Json -InputObject $raw
function Resolve-WinPath([string]$p) {
  if ([string]::IsNullOrEmpty($p)) { return '' }
  if ($p -match '^[\\/]{2}\?[\\/]([A-Za-z]:.*)$') { $p = $Matches[1] }
  $homeDir = $env:USERPROFILE
  if ([string]::IsNullOrEmpty($homeDir)) { $homeDir = $HOME }
  if ($p -eq '~') {
    $p = $homeDir
  } elseif ($p.StartsWith('~/') -or $p.StartsWith('~\')) {
    $p = Join-Path $homeDir ($p.Substring(2))
  }
  $p = $p.Replace('/', '\')
  if ($p.Length -gt 3) { $p = $p.TrimEnd('\') }
  return $p
}
function Test-Reparse([System.IO.FileSystemInfo]$item) {
  return (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0)
}
function Remove-LinkOnly([System.IO.FileSystemInfo]$item) {
  if (-not (Test-Reparse $item)) { return }
  if (($item.Attributes -band [System.IO.FileAttributes]::Directory) -ne 0) {
    [System.IO.Directory]::Delete($item.FullName, $false)
  } else {
    [System.IO.File]::Delete($item.FullName)
  }
}
function Get-NormTarget([System.IO.FileSystemInfo]$item) {
  try {
    $gi = Get-Item -LiteralPath $item.FullName -Force -ErrorAction Stop
    $t = @($gi.Target)[0]
    if ([string]::IsNullOrEmpty($t)) { return '' }
    if ($t.StartsWith('\??\')) { $t = $t.Substring(4) }
    return (Resolve-WinPath $t)
  } catch {
    return ''
  }
}
function Sync-Dir([string]$d, $links) {
  [void][System.IO.Directory]::CreateDirectory($d)
  $wanted = @{}
  foreach ($lnk in @($links)) {
    if ($null -ne $lnk -and -not [string]::IsNullOrEmpty($lnk.name)) {
      $wanted[$lnk.name.ToLowerInvariant()] = $true
    }
  }
  $di = New-Object System.IO.DirectoryInfo($d)
  $existingMap = @{}
  foreach ($existing in $di.GetFileSystemInfos()) {
    if ($existing.Name.StartsWith('.')) { continue }
    $k = $existing.Name.ToLowerInvariant()
    if ((Test-Reparse $existing) -and (-not $wanted.ContainsKey($k))) {
      Remove-LinkOnly $existing
    } else {
      $existingMap[$k] = $existing
    }
  }
  foreach ($lnk in @($links)) {
    if ($null -eq $lnk -or [string]::IsNullOrEmpty($lnk.name) -or [string]::IsNullOrEmpty($lnk.target)) { continue }
    $target = Resolve-WinPath $lnk.target
    if (-not [System.IO.Directory]::Exists($target)) { continue }
    $k = $lnk.name.ToLowerInvariant()
    if ($existingMap.ContainsKey($k)) {
      $info = $existingMap[$k]
      if (-not (Test-Reparse $info)) { continue }
      $curTarget = Get-NormTarget $info
      if (($info.Name -ceq $lnk.name) -and (-not [string]::IsNullOrEmpty($curTarget)) -and ($curTarget -ieq $target)) { continue }
      Remove-LinkOnly $info
    }
    [void](New-Item -ItemType Junction -Path $d -Name $lnk.name -Target $target)
  }
}
$dir = Resolve-WinPath ([string]$payload.dir)
$metaDir = Join-Path $dir '.openidea'
[void][System.IO.Directory]::CreateDirectory($metaDir)
$wsJsonPath = Join-Path $metaDir 'workspace.json'
[System.IO.File]::WriteAllText($wsJsonPath, [string]$payload.workspace_json, $utf8)
Sync-Dir $dir $payload.links
$sw = New-Object System.IO.StreamWriter([Console]::OpenStandardOutput(), $utf8)
$sw.WriteLine($dir)
$sw.Flush()"#;

/// Deletes only a managed workspace's symlinks, manifest, and empty directories.
/// Real files, real project directories, and additional metadata are preserved in place.
/// Symlinked workspace roots are rejected.
pub const DELETE_WORKSPACE_SCRIPT: &str = r#"set -eu
dir="$1"
case "$dir" in
  "~") dir="$HOME" ;;
  "~/"*) dir="$HOME/${dir#\~/}" ;;
esac
[ -d "$dir" ] && [ ! -L "$dir" ] || { echo 'Workspace directory is missing or is a symlink.' >&2; exit 1; }
manifest="$dir/.openidea/workspace.json"
[ -f "$manifest" ] && [ ! -L "$dir/.openidea" ] || { echo 'Managed workspace manifest is missing.' >&2; exit 1; }
for entry in "$dir"/*; do
  if [ -L "$entry" ]; then rm -- "$entry"; fi
done
rm -- "$manifest"
for d in "$dir/.openidea" "$dir"; do
  empty=1
  for entry in "$d"/* "$d"/.[!.]* "$d"/..?*; do
    [ -e "$entry" ] || [ -L "$entry" ] || continue
    empty=0
    break
  done
  [ "$empty" -eq 0 ] || rmdir -- "$d"
done
printf '%s\n' "$dir""#;

/// PowerShell equivalent of [`DELETE_WORKSPACE_SCRIPT`], taking `{ dir }` as UTF-8 JSON on stdin.
pub const DELETE_WORKSPACE_PS_SCRIPT: &str = r#"$ErrorActionPreference='Stop'
$u=New-Object System.Text.UTF8Encoding($false)
$sr=New-Object System.IO.StreamReader([Console]::OpenStandardInput(),$u)
$p=ConvertFrom-Json -InputObject $sr.ReadToEnd();$sr.Dispose()
function Resolve-WinPath([string]$s){
  $h=$env:USERPROFILE;if([string]::IsNullOrEmpty($h)){$h=$HOME}
  if($s -eq '~'){$s=$h}elseif($s.StartsWith('~/') -or $s.StartsWith('~\')){$s=Join-Path $h ($s.Substring(2))}
  return $s.Replace('/','\').TrimEnd('\')
}
function Test-Reparse([System.IO.FileSystemInfo]$i){return (($i.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0)}
$dir=Resolve-WinPath([string]$p.dir)
$root=Get-Item -LiteralPath $dir -Force
if((Test-Reparse $root) -or -not($root.PSIsContainer)){throw 'Workspace directory is missing or is a reparse point.'}
$meta=Join-Path $dir '.openidea';$manifest=Join-Path $meta 'workspace.json'
$metaInfo=Get-Item -LiteralPath $meta -Force
if((Test-Reparse $metaInfo) -or -not[System.IO.File]::Exists($manifest)){throw 'Managed workspace manifest is missing.'}
$items=@($root.GetFileSystemInfos())
foreach($i in $items){
  if($i.Name -eq '.openidea' -or -not(Test-Reparse $i)){continue}
  if(($i.Attributes -band [System.IO.FileAttributes]::Directory) -ne 0){[System.IO.Directory]::Delete($i.FullName,$false)}else{[System.IO.File]::Delete($i.FullName)}
}
[System.IO.File]::Delete($manifest)
if(@($metaInfo.GetFileSystemInfos()).Count -eq 0){[System.IO.Directory]::Delete($meta,$false)}
if(@($root.GetFileSystemInfos()).Count -eq 0){[System.IO.Directory]::Delete($dir,$false)}
$sw=New-Object System.IO.StreamWriter([Console]::OpenStandardOutput(),$u);$sw.WriteLine($dir);$sw.Flush()"#;

/// Produces a clean, cross-platform directory name from a workspace name (preserving Unicode
/// letters/digits such as Chinese names while replacing separators and unsafe chars with `-`).
pub fn sanitize_slug(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '.' {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches(['-', '.']);
    if trimmed.is_empty() {
        return "workspace".to_owned();
    }
    if is_windows_reserved_name(trimmed) {
        return format!("{trimmed}-ws");
    }
    trimmed.to_owned()
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Assigns clean, collision-free symlink/junction names for `paths`.
/// When two projects share the same folder name (e.g. `/a/api` and `/b/api`), prefixes them
/// with their parent directory name (`a-api`, `b-api`), falling back to a numeric suffix.
pub fn assign_link_names(paths: &[String]) -> Vec<(String, String)> {
    let mut norm_paths: Vec<String> = Vec::with_capacity(paths.len());
    for p in paths {
        let n = normalize_path(p).to_owned();
        if !n.is_empty() && !norm_paths.iter().any(|existing| paths_equal(existing, &n)) {
            norm_paths.push(n);
        }
    }

    let mut base_counts: BTreeMap<String, usize> = BTreeMap::new();
    for p in &norm_paths {
        let base = sanitize_link_name(basename(p));
        *base_counts.entry(base.to_lowercase()).or_default() += 1;
    }

    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::with_capacity(norm_paths.len());

    for path in norm_paths {
        let base = sanitize_link_name(basename(&path));
        let candidate = if base_counts.get(&base.to_lowercase()).copied().unwrap_or(0) > 1 {
            if let Some(parent) = parent_dir(&path) {
                let p_name = sanitize_link_name(basename(parent));
                if !p_name.is_empty() && p_name != "/" && p_name != "\\" {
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

        let count = used.entry(candidate.to_lowercase()).or_default();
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
        .filter(|&c| {
            !c.is_control() && !matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.').trim_end_matches(['.', ' ']);
    if cleaned.is_empty() {
        "project".to_owned()
    } else if is_windows_reserved_name(cleaned) {
        format!("{cleaned}-project")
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
        IsolatedMode::Auto => match native {
            NativeMode::Container { .. } => true,
            NativeMode::Attached { members, .. } => members.len() > 1 || has_manual_added,
            NativeMode::Single => has_manual_added,
        },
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
        NativeMode::Attached { members, .. } => members
            .first()
            .map(|m| basename(m))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| basename(workspace_root)),
        _ => basename(workspace_root),
    };
    let slug = sanitize_slug(raw_name);
    let norm_root = normalize_path(workspace_root).to_owned();

    let container_root = native.is_container().then_some(norm_root.clone());

    // If the Container Workspace's folder name ALREADY matches the workspace slug
    // (e.g. ~/workspaces/taurus for "taurus"), target that folder directly when standalone;
    // otherwise project under `<isolated_base_dir>/<slug>` (e.g. ~/.openidea/workspaces/taurusdb)
    // and materialize `.openidea/workspace.json` there so switching to it makes built-in
    // terminals show `pwd` = `<slug>` and `ls` = configured projects immediately.
    let same_name_container = native.is_container()
        && sanitize_slug(basename(&norm_root)).to_lowercase() == slug.to_lowercase();
    let dir = if same_name_container {
        norm_root
    } else {
        join_path(normalize_path(isolated_base_dir), &slug)
    };

    let workspace_json = if native.is_container() && !same_name_container {
        let ws_name = match native {
            NativeMode::Container { name, .. } if !name.trim().is_empty() => name.trim().to_owned(),
            _ => slug,
        };
        let projects_ipc: Vec<String> = links.iter().map(|(_, t)| t.replace('\\', "/")).collect();
        serde_json::to_string_pretty(&serde_json::json!({
            "version": 1,
            "name": ws_name,
            "projects": projects_ipc,
        }))
        .ok()
    } else {
        None
    };

    Some(ProjectionPlan {
        container_root,
        dir,
        links,
        workspace_json,
    })
}

/// Returns `true` if any path in the active workspace/plan is a Windows path.
pub fn is_windows_host(project_root: &str, plan: &ProjectionPlan) -> bool {
    is_windows_path(project_root)
        || plan.container_root.as_deref().is_some_and(is_windows_path)
        || is_windows_path(&plan.dir)
        || plan.links.iter().any(|(_, target)| is_windows_path(target))
}

/// Returns `true` if creating a workspace targets a Windows host.
pub fn is_windows_create(project_root: &str, target_dir: &str, links: &[(String, String)]) -> bool {
    is_windows_path(project_root)
        || is_windows_path(target_dir)
        || links.iter().any(|(_, target)| is_windows_path(target))
}

/// Returns `true` if `dir` is a direct child directory managed under `isolated_base_dir`
/// (supports both `~/...` relative-to-home bases and absolute bases on Windows and POSIX).
pub fn is_managed_isolated_dir(dir: &str, isolated_base_dir: &str) -> bool {
    let Some(parent) = parent_dir(dir) else {
        return false;
    };
    let base = normalize_path(isolated_base_dir);
    if let Some(rel) = base.strip_prefix("~/").or_else(|| base.strip_prefix("~\\")) {
        let rel_norm = rel.replace('\\', "/").trim_matches('/').to_lowercase();
        if rel_norm.is_empty() {
            return false;
        }
        let parent_norm = parent
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_lowercase();
        let needle = format!("/{rel_norm}");
        parent_norm.ends_with(&needle)
    } else {
        paths_equal(parent, base)
    }
}

/// Builds a deterministic fingerprint string so repeated lifecycle events can skip
/// redundant shell invocations when the workspace members and target have not changed.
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
    if let Some(wj) = &plan.workspace_json {
        out.push('|');
        out.push_str(wj);
    }
    out
}

/// Builds the argument vector for `project.run_process("sh", &args, None)` to sync links.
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

/// Builds `(args, stdin_json)` for `project.run_process("powershell", &args, Some(&stdin_json))`
/// to sync NTFS directory junctions on Windows.
pub fn sync_powershell_command(plan: &ProjectionPlan) -> (Vec<String>, String) {
    let args = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-Command".into(),
        SYNC_PS_SCRIPT.into(),
    ];
    let links: Vec<serde_json::Value> = plan
        .links
        .iter()
        .map(|(name, target)| serde_json::json!({ "name": name, "target": target }))
        .collect();
    let payload = serde_json::json!({
        "ws_root": plan.container_root.clone().unwrap_or_default(),
        "iso_dir": plan.dir,
        "workspace_json": plan.workspace_json.clone().unwrap_or_default(),
        "links": links,
    })
    .to_string();
    (args, payload)
}

/// Builds the argument vector for `project.run_process("sh", &args, Some(&workspace_json))`
/// to create a new standalone workspace directory with `.openidea/workspace.json` and links.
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

/// Builds `(args, stdin_json)` for `project.run_process("powershell", &args, Some(&stdin_json))`
/// to create a new standalone workspace directory with `.openidea\workspace.json` and junctions.
pub fn create_workspace_powershell_command(
    dir: &str,
    workspace_json: &str,
    links: &[(String, String)],
) -> (Vec<String>, String) {
    let args = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-Command".into(),
        CREATE_WORKSPACE_PS_SCRIPT.into(),
    ];
    let link_objs: Vec<serde_json::Value> = links
        .iter()
        .map(|(name, target)| serde_json::json!({ "name": name, "target": target }))
        .collect();
    let payload = serde_json::json!({
        "dir": dir,
        "workspace_json": workspace_json,
        "links": link_objs,
    })
    .to_string();
    (args, payload)
}

/// Builds the argument vector for safely deleting a managed workspace with `sh`.
pub fn delete_workspace_command_args(dir: &str) -> Vec<String> {
    vec![
        "-c".into(),
        DELETE_WORKSPACE_SCRIPT.into(),
        "_".into(),
        dir.to_owned(),
    ]
}

/// Builds `(args, stdin_json)` for safely deleting a managed workspace with PowerShell.
pub fn delete_workspace_powershell_command(dir: &str) -> (Vec<String>, String) {
    let args = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-Command".into(),
        DELETE_WORKSPACE_PS_SCRIPT.into(),
    ];
    (args, serde_json::json!({ "dir": dir }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_with_matching_folder_name_targets_same_dir() {
        let native = NativeMode::Container {
            name: "taurus".into(),
            members: vec![
                "/Users/alice/projects/blog".into(),
                "/Users/alice/projects/skillset".into(),
            ],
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

        assert_eq!(
            plan.container_root.as_deref(),
            Some("/Users/alice/workspaces/taurus")
        );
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
            members: vec![
                "/Users/alice/projects/huawei-ppt-test".into(),
                "/Users/alice/projects/pi-harness".into(),
            ],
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
        assert_eq!(
            plan.container_root.as_deref(),
            Some("/Users/alice/workspace")
        );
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

    #[test]
    fn preserves_unicode_workspace_names_and_guards_windows_reserved_names() {
        assert_eq!(sanitize_slug("测试工作区"), "测试工作区");
        assert_eq!(sanitize_slug("项目 A / B"), "项目-A-B");
        assert_eq!(sanitize_slug("CON"), "CON-ws");
        assert_eq!(sanitize_slug("nul.txt"), "nul.txt-ws");
        assert_eq!(sanitize_slug("   "), "workspace");
    }

    #[test]
    fn builds_windows_powershell_sync_and_create_payloads() {
        let native = NativeMode::Container {
            name: "金牛座".into(),
            members: vec![r"D:\code\api".into(), r"D:\code\web".into()],
        };
        let plan = plan_projection(
            IsolatedMode::Auto,
            &native,
            r"C:\Users\alice\workspace",
            native.members(),
            false,
            DEFAULT_WORKSPACES_BASE,
        )
        .unwrap();

        assert!(is_windows_host(r"C:\Users\alice\workspace", &plan));
        assert_eq!(
            plan.container_root.as_deref(),
            Some(r"C:\Users\alice\workspace")
        );
        assert_eq!(plan.dir, "~/.openidea/workspaces/金牛座");

        let (args, stdin_json) = sync_powershell_command(&plan);
        assert_eq!(args[0], "-NoProfile");
        assert_eq!(args[4], "-Command");
        let parsed: serde_json::Value = serde_json::from_str(&stdin_json).unwrap();
        assert_eq!(parsed["ws_root"], r"C:\Users\alice\workspace");
        assert_eq!(parsed["iso_dir"], "~/.openidea/workspaces/金牛座");
        assert_eq!(parsed["links"][0]["name"], "api");
        assert_eq!(parsed["links"][0]["target"], r"D:\code\api");

        assert!(is_managed_isolated_dir(
            r"C:\Users\alice\.openidea\workspaces\金牛座",
            DEFAULT_WORKSPACES_BASE
        ));
        assert!(!is_managed_isolated_dir(
            r"D:\custom\dir",
            DEFAULT_WORKSPACES_BASE
        ));
    }

    #[test]
    fn projection_scripts_fit_within_openidea_max_arg_bytes() {
        // OpenIDEA enforces MAX_ARG_BYTES = 4096 per process argument in wit_host.rs.
        const MAX_ARG_BYTES: usize = 4096;
        assert!(
            SYNC_SCRIPT.len() <= MAX_ARG_BYTES,
            "SYNC_SCRIPT too large: {}",
            SYNC_SCRIPT.len()
        );
        assert!(
            CREATE_WORKSPACE_SCRIPT.len() <= MAX_ARG_BYTES,
            "CREATE_WORKSPACE_SCRIPT too large: {}",
            CREATE_WORKSPACE_SCRIPT.len()
        );
        assert!(
            SYNC_PS_SCRIPT.len() <= MAX_ARG_BYTES,
            "SYNC_PS_SCRIPT too large: {}",
            SYNC_PS_SCRIPT.len()
        );
        assert!(
            CREATE_WORKSPACE_PS_SCRIPT.len() <= MAX_ARG_BYTES,
            "CREATE_WORKSPACE_PS_SCRIPT too large: {}",
            CREATE_WORKSPACE_PS_SCRIPT.len()
        );
        assert!(
            DELETE_WORKSPACE_SCRIPT.len() <= MAX_ARG_BYTES,
            "DELETE_WORKSPACE_SCRIPT too large: {}",
            DELETE_WORKSPACE_SCRIPT.len()
        );
        assert!(
            DELETE_WORKSPACE_PS_SCRIPT.len() <= MAX_ARG_BYTES,
            "DELETE_WORKSPACE_PS_SCRIPT too large: {}",
            DELETE_WORKSPACE_PS_SCRIPT.len()
        );
    }

    #[cfg(unix)]
    #[test]
    fn sync_script_adds_and_removes_links_without_touching_original_projects() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let base =
            std::env::temp_dir().join(format!("openidea-ws-sync-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let project_a = base.join("original-a");
        let project_b = base.join("original-b");
        let workspace = base.join("managed-workspace");
        std::fs::create_dir_all(project_a.clone()).unwrap();
        std::fs::create_dir_all(project_b.clone()).unwrap();
        std::fs::write(project_a.join("README.md"), "a").unwrap();
        std::fs::write(project_b.join("README.md"), "b").unwrap();

        let mut plan = ProjectionPlan {
            container_root: None,
            dir: workspace.to_string_lossy().into_owned(),
            links: assign_link_names(&[
                project_a.to_string_lossy().into_owned(),
                project_b.to_string_lossy().into_owned(),
            ]),
            workspace_json: Some("two-projects".into()),
        };
        let run = |plan: &ProjectionPlan| {
            let mut child = Command::new("sh")
                .args(sync_command_args(plan))
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(plan.workspace_json.as_deref().unwrap().as_bytes())
                .unwrap();
            child.wait_with_output().unwrap()
        };

        let out = run(&plan);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            std::fs::read_link(workspace.join("original-a")).unwrap(),
            project_a
        );
        assert_eq!(
            std::fs::read_link(workspace.join("original-b")).unwrap(),
            project_b
        );

        plan.links = assign_link_names(&[project_a.to_string_lossy().into_owned()]);
        plan.workspace_json = Some("one-project".into());
        let out = run(&plan);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(workspace.join("original-a").exists());
        assert!(!workspace.join("original-b").exists());
        assert_eq!(
            std::fs::read_to_string(project_a.join("README.md")).unwrap(),
            "a"
        );
        assert_eq!(
            std::fs::read_to_string(project_b.join("README.md")).unwrap(),
            "b"
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join(".openidea/workspace.json")).unwrap(),
            "one-project\n"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn delete_workspace_script_preserves_real_content_and_metadata() {
        use std::os::unix::fs::symlink;
        use std::process::Command;

        let base =
            std::env::temp_dir().join(format!("openidea-ws-delete-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("original-project");
        let workspace = base.join("managed-workspace");
        std::fs::create_dir_all(project.clone()).unwrap();
        std::fs::create_dir_all(workspace.join(".openidea")).unwrap();
        std::fs::write(project.join("README.md"), "original").unwrap();
        std::fs::write(workspace.join(".openidea/workspace.json"), "{}").unwrap();
        symlink(&project, workspace.join("project")).unwrap();

        let args = delete_workspace_command_args(workspace.to_str().unwrap());
        let out = Command::new("sh").args(&args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!workspace.exists());
        assert_eq!(
            std::fs::read_to_string(project.join("README.md")).unwrap(),
            "original"
        );

        let real_project = workspace.join("openidea-py-playground");
        std::fs::create_dir_all(&real_project).unwrap();
        std::fs::create_dir_all(workspace.join(".openidea")).unwrap();
        std::fs::write(real_project.join("README.md"), "keep").unwrap();
        std::fs::write(workspace.join(".openidea/workspace.json"), "{}").unwrap();
        std::fs::write(workspace.join(".openidea/changelists.json"), "changelists").unwrap();
        std::fs::write(workspace.join(".openidea/.gitignore"), "ignore").unwrap();
        symlink(&project, workspace.join("project")).unwrap();

        let out = Command::new("sh").args(&args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(workspace.exists());
        assert!(std::fs::symlink_metadata(workspace.join("project")).is_err());
        assert!(!workspace.join(".openidea/workspace.json").exists());
        assert_eq!(
            std::fs::read_to_string(real_project.join("README.md")).unwrap(),
            "keep"
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join(".openidea/changelists.json")).unwrap(),
            "changelists"
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join(".openidea/.gitignore")).unwrap(),
            "ignore"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn delete_workspace_powershell_preserves_real_content_and_metadata() {
        use std::io::Write;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let base =
            std::env::temp_dir().join(format!("openidea-ws-delete-ps-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("original-project");
        let workspace = base.join("managed-workspace");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("README.md"), "original").unwrap();

        let run = |args: &[String], stdin: String| {
            let mut child = Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(stdin.as_bytes())
                .unwrap();
            child.wait_with_output().unwrap()
        };
        let links = vec![("project".into(), project.to_string_lossy().into_owned())];
        let (args, stdin) =
            create_workspace_powershell_command(workspace.to_str().unwrap(), "{}", &links);
        let out = run(&args, stdin);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );

        let real_project = workspace.join("openidea-py-playground");
        std::fs::create_dir_all(&real_project).unwrap();
        std::fs::write(real_project.join("README.md"), "keep").unwrap();
        std::fs::write(workspace.join(".openidea/changelists.json"), "changelists").unwrap();
        std::fs::write(workspace.join(".openidea/.gitignore"), "ignore").unwrap();

        let (args, stdin) = delete_workspace_powershell_command(workspace.to_str().unwrap());
        let out = run(&args, stdin);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(workspace.exists());
        assert!(std::fs::symlink_metadata(workspace.join("project")).is_err());
        assert!(!workspace.join(".openidea/workspace.json").exists());
        assert_eq!(
            std::fs::read_to_string(real_project.join("README.md")).unwrap(),
            "keep"
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join(".openidea/changelists.json")).unwrap(),
            "changelists"
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join(".openidea/.gitignore")).unwrap(),
            "ignore"
        );
        assert_eq!(
            std::fs::read_to_string(project.join("README.md")).unwrap(),
            "original"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_powershell_sync_matches_openidea_create_no_window_spawn() {
        use std::io::Write;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let base = std::env::temp_dir().join(format!("openidea-ws-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let fake_home = base.join("home");
        let ws_root = base.join("workspace");
        let proj_api = base.join("projects").join("api");
        let proj_wiki = base.join("my-wiki");
        for dir in [
            ws_root.join(".openidea"),
            proj_api.clone(),
            proj_wiki.clone(),
        ] {
            std::fs::create_dir_all(&dir).unwrap();
        }
        std::fs::write(proj_api.join("README.md"), "api-ok").unwrap();
        std::fs::write(proj_wiki.join("README.md"), "wiki-ok").unwrap();

        // Pass forward-slash target paths (the exact format OpenIDEA writes in workspace.json).
        let api_ipc = proj_api.to_string_lossy().replace('\\', "/");
        let wiki_ipc = proj_wiki.to_string_lossy().replace('\\', "/");
        let ws_ipc = ws_root.to_string_lossy().replace('\\', "/");

        let native = NativeMode::Container {
            name: "测试空间".into(),
            members: vec![api_ipc, wiki_ipc],
        };
        let plan = plan_projection(
            IsolatedMode::Auto,
            &native,
            &ws_ipc,
            native.members(),
            false,
            DEFAULT_WORKSPACES_BASE,
        )
        .unwrap();
        let (args, stdin_json) = sync_powershell_command(&plan);

        let mut child = Command::new("powershell")
            .creation_flags(CREATE_NO_WINDOW)
            .env("USERPROFILE", &fake_home)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn powershell");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin_json.as_bytes())
            .unwrap();
        let out = child.wait_with_output().expect("wait powershell");
        assert!(
            out.status.success(),
            "powershell failed ({:?}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        let resolved = String::from_utf8(out.stdout).unwrap().trim().to_owned();
        let expected_iso = fake_home
            .join(".openidea")
            .join("workspaces")
            .join("测试空间");
        assert_eq!(resolved, expected_iso.to_string_lossy());

        // Verify junctions exist in BOTH D:\workspace (in-place) and the named isolated directory.
        assert_eq!(
            std::fs::read_to_string(ws_root.join("api").join("README.md")).unwrap(),
            "api-ok"
        );
        assert_eq!(
            std::fs::read_to_string(ws_root.join("my-wiki").join("README.md")).unwrap(),
            "wiki-ok"
        );
        assert_eq!(
            std::fs::read_to_string(expected_iso.join("api").join("README.md")).unwrap(),
            "api-ok"
        );
        assert_eq!(
            std::fs::read_to_string(expected_iso.join("my-wiki").join("README.md")).unwrap(),
            "wiki-ok"
        );

        // Verify materialized .openidea/workspace.json (UTF-8 without BOM) inside the named isolated directory.
        let ws_json_bytes =
            std::fs::read(expected_iso.join(".openidea").join("workspace.json")).unwrap();
        assert!(
            !(ws_json_bytes.len() >= 3
                && ws_json_bytes[0] == 0xEF
                && ws_json_bytes[1] == 0xBB
                && ws_json_bytes[2] == 0xBF),
            "materialized workspace.json must not contain UTF-8 BOM"
        );
        let ws_json_text = String::from_utf8(ws_json_bytes).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&ws_json_text).unwrap();
        assert_eq!(parsed["version"], 1);
        assert_eq!(parsed["name"], "测试空间");
        assert_eq!(parsed["projects"].as_array().unwrap().len(), 2);

        let _ = std::fs::remove_dir_all(&base);
    }
}
