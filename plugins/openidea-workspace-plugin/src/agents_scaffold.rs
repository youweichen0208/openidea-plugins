//! Embedded lightweight `AGENTS.md` scaffold and safe cross-platform materialization commands.
//!
//! Guarantees:
//! - Only writes into the target workspace root (`AGENTS.md` + `.agents/...`), never into member repos.
//! - Never overwrites existing files or symlinks (safe to run on already-populated workspaces).
//! - Both POSIX `sh` and Windows PowerShell scripts stay well within OpenIDEA's 4096-byte arg limit.

const ROOT_AGENTS_TEMPLATE: &str = include_str!("../templates/agents/AGENTS.md");
const REPO_AGENTS_TEMPLATE: &str = include_str!("../templates/agents/repo-agents.template.md");
const KB_AGENTS_TEMPLATE: &str = include_str!("../templates/agents/kb-agents.template.md");
const BOOTSTRAP_GUIDE_TEMPLATE: &str = include_str!("../templates/agents/bootstrap-agents.md");
const REPOS_GITKEEP: &str =
    "# 集中存放各代码仓的轻量 Agent 指引（不进入各仓 VCS，每仓一个 <repo-name>.md）\n";
const CROSS_REPO_GITKEEP: &str =
    "# 存放从根 AGENTS.md 拆出的复杂跨仓调用链或发布协议专题文档\n";

/// A relative file entry materialized into a workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScaffoldFile {
    pub path: &'static str,
    pub content: String,
}

/// Static POSIX `sh` script that reads line-counted file records from stdin and writes only missing files.
pub const SCAFFOLD_AGENTS_SCRIPT: &str = r#"set -eu
dir="$1"
case "$dir" in
  "~") dir="$HOME" ;;
  "~/"*) dir="$HOME/${dir#\~/}" ;;
esac
[ -d "$dir" ] && [ ! -L "$dir" ] || { echo 'Workspace directory is missing or is a symlink.' >&2; exit 1; }
created=0
skipped=0
while IFS= read -r rel; do
  [ -n "$rel" ] || continue
  IFS= read -r count
  dest="$dir/$rel"
  if [ -e "$dest" ] || [ -L "$dest" ]; then
    skipped=$((skipped + 1))
    i=0
    while [ "$i" -lt "$count" ]; do
      IFS= read -r _
      i=$((i + 1))
    done
  else
    mkdir -p -- "${dest%/*}"
    created=$((created + 1))
    {
      i=0
      while [ "$i" -lt "$count" ]; do
        IFS= read -r line
        printf '%s\n' "$line"
        i=$((i + 1))
      done
    } > "$dest"
  fi
done
printf '%s %s\n' "$created" "$skipped""#;

/// Static Windows PowerShell script that reads UTF-8 JSON `{ dir, files: [{ path, content }] }` from stdin
/// and writes only missing files (UTF-8 without BOM).
pub const SCAFFOLD_AGENTS_PS_SCRIPT: &str = r#"$ErrorActionPreference='Stop'
$u=New-Object System.Text.UTF8Encoding($false)
$sr=New-Object System.IO.StreamReader([Console]::OpenStandardInput(),$u)
$p=ConvertFrom-Json -InputObject $sr.ReadToEnd();$sr.Dispose()
function Resolve-WinPath([string]$s){
  if([string]::IsNullOrEmpty($s)){return ''}
  if($s -match '^[\\/]{2}\?[\\/]([A-Za-z]:.*)$'){$s=$Matches[1]}
  $h=$env:USERPROFILE;if([string]::IsNullOrEmpty($h)){$h=$HOME}
  if($s -eq '~'){$s=$h}elseif($s.StartsWith('~/') -or $s.StartsWith('~\')){$s=Join-Path $h ($s.Substring(2))}
  $s=$s.Replace('/','\');if($s.Length -gt 3){$s=$s.TrimEnd('\')};return $s
}
function Test-Reparse([System.IO.FileSystemInfo]$i){return (($i.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0)}
$dir=Resolve-WinPath([string]$p.dir)
if(-not[System.IO.Directory]::Exists($dir)){throw 'Workspace directory is missing.'}
$root=Get-Item -LiteralPath $dir -Force
if(Test-Reparse $root){throw 'Workspace directory is a reparse point.'}
$created=0;$skipped=0
foreach($f in @($p.files)){
  $rel=([string]$f.path).Replace('/','\')
  $dest=Join-Path $dir $rel
  if([System.IO.File]::Exists($dest) -or [System.IO.Directory]::Exists($dest)){$skipped++;continue}
  $parent=[System.IO.Path]::GetDirectoryName($dest)
  if(-not[string]::IsNullOrEmpty($parent)){[void][System.IO.Directory]::CreateDirectory($parent)}
  [System.IO.File]::WriteAllText($dest,[string]$f.content,$u)
  $created++
}
$sw=New-Object System.IO.StreamWriter([Console]::OpenStandardOutput(),$u);$sw.WriteLine("$created $skipped");$sw.Flush()"#;

fn normalize_lf(raw: &str) -> String {
    let mut out = raw.replace("\r\n", "\n");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Returns the complete set of scaffold files for `workspace_name`.
pub fn build_scaffold_files(workspace_name: &str) -> Vec<ScaffoldFile> {
    let clean_name = workspace_name.trim().replace(['\r', '\n'], " ");
    let root_agents = if clean_name.is_empty() {
        normalize_lf(ROOT_AGENTS_TEMPLATE)
    } else {
        normalize_lf(&ROOT_AGENTS_TEMPLATE.replacen(
            "# [UNFILLED: Workspace 名称] — Workspace Agent Guide",
            &format!("# {clean_name} — Workspace Agent Guide"),
            1,
        ))
    };

    vec![
        ScaffoldFile {
            path: "AGENTS.md",
            content: root_agents,
        },
        ScaffoldFile {
            path: ".agents/templates/repo-agents.template.md",
            content: normalize_lf(REPO_AGENTS_TEMPLATE),
        },
        ScaffoldFile {
            path: ".agents/templates/kb-agents.template.md",
            content: normalize_lf(KB_AGENTS_TEMPLATE),
        },
        ScaffoldFile {
            path: ".agents/workflows/bootstrap-agents.md",
            content: normalize_lf(BOOTSTRAP_GUIDE_TEMPLATE),
        },
        ScaffoldFile {
            path: ".agents/repos/.gitkeep",
            content: normalize_lf(REPOS_GITKEEP),
        },
        ScaffoldFile {
            path: ".agents/cross-repo/.gitkeep",
            content: normalize_lf(CROSS_REPO_GITKEEP),
        },
    ]
}

fn encode_posix_stdin(files: &[ScaffoldFile]) -> String {
    let mut out = String::new();
    for file in files {
        let body = file.content.strip_suffix('\n').unwrap_or(&file.content);
        let line_count = if body.is_empty() {
            0
        } else {
            body.split('\n').count()
        };
        out.push_str(file.path);
        out.push('\n');
        out.push_str(&line_count.to_string());
        out.push('\n');
        if line_count > 0 {
            out.push_str(body);
            out.push('\n');
        }
    }
    out
}

/// Builds `(args, stdin)` for `project.run_process("sh", &args, Some(&stdin))`.
pub fn scaffold_agents_command(dir: &str, workspace_name: &str) -> (Vec<String>, String) {
    let args = vec![
        "-c".into(),
        SCAFFOLD_AGENTS_SCRIPT.into(),
        "_".into(),
        dir.to_owned(),
    ];
    let files = build_scaffold_files(workspace_name);
    let stdin = encode_posix_stdin(&files);
    (args, stdin)
}

/// Builds `(args, stdin_json)` for `project.run_process("powershell", &args, Some(&stdin_json))`.
pub fn scaffold_agents_powershell_command(
    dir: &str,
    workspace_name: &str,
) -> (Vec<String>, String) {
    let args = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-Command".into(),
        SCAFFOLD_AGENTS_PS_SCRIPT.into(),
    ];
    let files: Vec<serde_json::Value> = build_scaffold_files(workspace_name)
        .into_iter()
        .map(|f| serde_json::json!({ "path": f.path, "content": f.content }))
        .collect();
    let payload = serde_json::json!({
        "dir": dir,
        "files": files,
    })
    .to_string();
    (args, payload)
}

/// Parses `"<created> <skipped>"` output returned by the scaffold scripts.
pub fn parse_scaffold_counts(stdout: &str) -> Option<(usize, usize)> {
    let mut parts = stdout.split_whitespace();
    let created = parts.next()?.parse::<usize>().ok()?;
    let skipped = parts.next()?.parse::<usize>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((created, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaffold_scripts_fit_within_openidea_max_arg_bytes() {
        const MAX_ARG_BYTES: usize = 4096;
        assert!(!SCAFFOLD_AGENTS_SCRIPT.is_empty());
        assert!(
            SCAFFOLD_AGENTS_SCRIPT.len() <= MAX_ARG_BYTES,
            "SCAFFOLD_AGENTS_SCRIPT too large: {}",
            SCAFFOLD_AGENTS_SCRIPT.len()
        );
        assert!(!SCAFFOLD_AGENTS_PS_SCRIPT.is_empty());
        assert!(
            SCAFFOLD_AGENTS_PS_SCRIPT.len() <= MAX_ARG_BYTES,
            "SCAFFOLD_AGENTS_PS_SCRIPT too large: {}",
            SCAFFOLD_AGENTS_PS_SCRIPT.len()
        );
    }

    #[test]
    fn builds_all_scaffold_files_with_workspace_name_and_safe_paths() {
        let files = build_scaffold_files("taurus");
        let paths: Vec<&str> = files.iter().map(|f| f.path).collect();
        assert_eq!(
            paths,
            vec![
                "AGENTS.md",
                ".agents/templates/repo-agents.template.md",
                ".agents/templates/kb-agents.template.md",
                ".agents/workflows/bootstrap-agents.md",
                ".agents/repos/.gitkeep",
                ".agents/cross-repo/.gitkeep",
            ]
        );
        assert!(files[0].content.contains("# taurus — Workspace Agent Guide"));
        for file in &files {
            assert!(!file.path.starts_with('/'));
            assert!(!file.path.contains(".."));
            assert!(file.content.ends_with('\n'));
            assert!(!file.content.contains('\r'));
        }

        let blank = build_scaffold_files("   ");
        assert!(
            blank[0]
                .content
                .contains("# [UNFILLED: Workspace 名称] — Workspace Agent Guide")
        );
    }

    #[test]
    fn builds_powershell_json_payload_and_parses_counts() {
        let (args, stdin) = scaffold_agents_powershell_command(
            r"C:\Users\alice\.openidea\workspaces\taurus",
            "taurus",
        );
        assert!(args.iter().any(|a| a == SCAFFOLD_AGENTS_PS_SCRIPT));
        let payload: serde_json::Value = serde_json::from_str(&stdin).unwrap();
        assert_eq!(
            payload["dir"],
            r"C:\Users\alice\.openidea\workspaces\taurus"
        );
        let files = payload["files"].as_array().unwrap();
        assert_eq!(files.len(), 6);
        assert_eq!(files[0]["path"], "AGENTS.md");
        assert!(
            files[0]["content"]
                .as_str()
                .unwrap()
                .contains("# taurus — Workspace Agent Guide")
        );

        assert_eq!(parse_scaffold_counts("6 0\n"), Some((6, 0)));
        assert_eq!(parse_scaffold_counts("1 5\r\n"), Some((1, 5)));
        assert_eq!(parse_scaffold_counts("invalid"), None);
    }

    #[cfg(unix)]
    #[test]
    fn posix_scaffold_script_writes_missing_files_preserves_existing_and_rejects_symlinks() {
        use std::io::Write;
        use std::os::unix::fs::symlink;
        use std::process::{Command, Stdio};

        let base = std::env::temp_dir().join(format!(
            "openidea-ws-agents-scaffold-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let workspace = base.join("taurus");
        let real_link = base.join("symlink-ws");
        std::fs::create_dir_all(&workspace).unwrap();
        symlink(&workspace, &real_link).unwrap();

        let run = |dir: &std::path::Path, name: &str| {
            let (args, stdin) = scaffold_agents_command(dir.to_str().unwrap(), name);
            let mut child = Command::new("sh")
                .args(&args)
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

        // 1. Fresh workspace creates all 6 files byte-for-byte verbatim.
        let out = run(&workspace, "taurus");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            parse_scaffold_counts(&String::from_utf8_lossy(&out.stdout)),
            Some((6, 0))
        );
        for expected in build_scaffold_files("taurus") {
            let actual = std::fs::read_to_string(workspace.join(expected.path)).unwrap();
            assert_eq!(actual, expected.content, "mismatch for {}", expected.path);
        }

        // 2. Existing files are never overwritten; only missing files are restored.
        std::fs::write(workspace.join("AGENTS.md"), "# Custom Guide\n").unwrap();
        std::fs::remove_file(workspace.join(".agents/repos/.gitkeep")).unwrap();
        let out2 = run(&workspace, "taurus");
        assert!(
            out2.status.success(),
            "{}",
            String::from_utf8_lossy(&out2.stderr)
        );
        assert_eq!(
            parse_scaffold_counts(&String::from_utf8_lossy(&out2.stdout)),
            Some((1, 5))
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join("AGENTS.md")).unwrap(),
            "# Custom Guide\n"
        );
        assert!(workspace.join(".agents/repos/.gitkeep").is_file());

        // 3. Symlinked workspace root is rejected.
        let out3 = run(&real_link, "taurus");
        assert!(!out3.status.success());

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn powershell_scaffold_script_writes_missing_files_and_preserves_existing() {
        use std::io::Write;
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let base = std::env::temp_dir().join(format!(
            "openidea-ws-agents-scaffold-ps-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let workspace = base.join("taurus");
        std::fs::create_dir_all(&workspace).unwrap();

        let run = |dir: &std::path::Path, name: &str| {
            let (args, stdin) = scaffold_agents_powershell_command(dir.to_str().unwrap(), name);
            let mut child = Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args(&args)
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

        let out = run(&workspace, "taurus");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            parse_scaffold_counts(&String::from_utf8_lossy(&out.stdout)),
            Some((6, 0))
        );
        std::fs::write(workspace.join("AGENTS.md"), "# Custom Guide\n").unwrap();
        let out2 = run(&workspace, "taurus");
        assert!(
            out2.status.success(),
            "{}",
            String::from_utf8_lossy(&out2.stderr)
        );
        assert_eq!(
            parse_scaffold_counts(&String::from_utf8_lossy(&out2.stdout)),
            Some((0, 6))
        );
        assert_eq!(
            std::fs::read_to_string(workspace.join("AGENTS.md")).unwrap(),
            "# Custom Guide\n"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }
}
