//! Pure Git command-argument builders, porcelain status parsing, and Output report formatting.

/// Arguments for `git` to inspect repository status in `dir`.
pub fn status_args(dir: &str) -> Vec<String> {
    vec![
        "-C".into(),
        dir.into(),
        "status".into(),
        "--porcelain=v1".into(),
        "--branch".into(),
    ]
}

/// Arguments for `git` to fast-forward pull repository `dir`.
pub fn pull_args(dir: &str) -> Vec<String> {
    vec!["-C".into(), dir.into(), "pull".into(), "--ff-only".into()]
}

/// Parsed summary of `git status --porcelain=v1 --branch`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoStatus {
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub gone: bool,
    pub staged: usize,
    pub modified: usize,
    pub untracked: usize,
}

impl RepoStatus {
    pub fn total_changes(&self) -> usize {
        self.staged + self.modified + self.untracked
    }

    pub fn is_clean(&self) -> bool {
        self.total_changes() == 0
    }

    pub fn sync_label(&self) -> String {
        if self.gone {
            return "upstream gone".into();
        }
        match (self.ahead, self.behind) {
            (0, 0) => {
                if self.upstream.is_some() {
                    "synced".into()
                } else {
                    "no upstream".into()
                }
            }
            (a, 0) => format!("+{a}"),
            (0, b) => format!("-{b}"),
            (a, b) => format!("+{a} -{b}"),
        }
    }

    pub fn changes_label(&self) -> String {
        if self.is_clean() {
            return "clean".into();
        }
        let mut parts = Vec::new();
        if self.staged > 0 {
            parts.push(format!("{} staged", self.staged));
        }
        if self.modified > 0 {
            parts.push(format!("{} modified", self.modified));
        }
        if self.untracked > 0 {
            parts.push(format!("{} untracked", self.untracked));
        }
        parts.join(", ")
    }
}

/// Parses stdout from `git status --porcelain=v1 --branch`.
pub fn parse_status(stdout: &str) -> RepoStatus {
    let mut branch = String::from("(unknown)");
    let mut upstream = None;
    let mut ahead = 0;
    let mut behind = 0;
    let mut gone = false;
    let mut staged = 0;
    let mut modified = 0;
    let mut untracked = 0;

    for line in stdout.lines() {
        if let Some(header) = line.strip_prefix("## ") {
            parse_branch_header(
                header,
                &mut branch,
                &mut upstream,
                &mut ahead,
                &mut behind,
                &mut gone,
            );
            continue;
        }
        let bytes = line.as_bytes();
        if bytes.len() < 2 {
            continue;
        }
        if bytes[0] == b'?' && bytes[1] == b'?' {
            untracked += 1;
        } else if bytes[0] == b'!' && bytes[1] == b'!' {
            // ignored entry
        } else {
            if bytes[0] != b' ' {
                staged += 1;
            }
            if bytes[1] != b' ' {
                modified += 1;
            }
        }
    }

    RepoStatus {
        branch,
        upstream,
        ahead,
        behind,
        gone,
        staged,
        modified,
        untracked,
    }
}

fn parse_branch_header(
    header: &str,
    branch: &mut String,
    upstream: &mut Option<String>,
    ahead: &mut u32,
    behind: &mut u32,
    gone: &mut bool,
) {
    if header.starts_with("HEAD (no branch)") {
        *branch = "HEAD (detached)".into();
        return;
    }
    if let Some(name) = header
        .strip_prefix("No commits yet on ")
        .or_else(|| header.strip_prefix("Initial commit on "))
    {
        *branch = name.trim().into();
        return;
    }

    let (ref_part, bracket_part) = match header.split_once(" [") {
        Some((r, b)) => (r, Some(b.trim_end_matches(']'))),
        None => (header, None),
    };

    if let Some((local, remote)) = ref_part.split_once("...") {
        *branch = local.trim().into();
        let remote = remote.trim();
        if !remote.is_empty() {
            *upstream = Some(remote.into());
        }
    } else {
        *branch = ref_part.trim().into();
    }

    if let Some(info) = bracket_part {
        for token in info.split(',').map(str::trim) {
            if let Some(n) = token.strip_prefix("ahead ") {
                *ahead = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = token.strip_prefix("behind ") {
                *behind = n.trim().parse().unwrap_or(0);
            } else if token == "gone" {
                *gone = true;
            }
        }
    }
}

/// Formats a multi-repository status report for the Output panel.
pub fn format_status_table(root: &str, rows: &[(String, Result<RepoStatus, String>)]) -> String {
    let mut out = format!("=== Workspace Git Status ===\nRoot: {root}\n\n");
    if rows.is_empty() {
        out.push_str("No Git repositories found in this workspace.\n");
        return out;
    }

    let name_w = rows.iter().map(|(n, _)| n.len()).max().unwrap_or(7).max(7);
    let branch_w = rows
        .iter()
        .map(|(_, r)| match r {
            Ok(s) => s.branch.len(),
            Err(_) => 5,
        })
        .max()
        .unwrap_or(6)
        .max(6);
    let sync_w = rows
        .iter()
        .map(|(_, r)| match r {
            Ok(s) => s.sync_label().len(),
            Err(_) => 1,
        })
        .max()
        .unwrap_or(4)
        .max(4);

    out.push_str(&format!(
        "{:<name_w$}  {:<branch_w$}  {:<sync_w$}  {}\n",
        "PROJECT", "BRANCH", "SYNC", "WORKING TREE"
    ));
    out.push_str(&format!(
        "{}  {}  {}  {}\n",
        "-".repeat(name_w),
        "-".repeat(branch_w),
        "-".repeat(sync_w),
        "-".repeat(16)
    ));

    for (name, res) in rows {
        match res {
            Ok(status) => {
                out.push_str(&format!(
                    "{:<name_w$}  {:<branch_w$}  {:<sync_w$}  {}\n",
                    name,
                    status.branch,
                    status.sync_label(),
                    status.changes_label()
                ));
            }
            Err(err) => {
                out.push_str(&format!(
                    "{:<name_w$}  {:<branch_w$}  {:<sync_w$}  error: {}\n",
                    name,
                    "error",
                    "-",
                    err.trim()
                ));
            }
        }
    }

    out
}

/// Outcome of running `git pull --ff-only` in one repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PullOutcome {
    UpToDate,
    Updated(String),
    Failed(String),
}

impl PullOutcome {
    pub fn from_output(status: Option<i32>, stdout: &str, stderr: &str) -> Self {
        if status == Some(0) {
            let trimmed = stdout.trim();
            if trimmed.contains("Already up to date") || trimmed.contains("Already up-to-date") {
                Self::UpToDate
            } else {
                let first_line = trimmed
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("updated")
                    .to_owned();
                Self::Updated(first_line)
            }
        } else {
            let msg = if !stderr.trim().is_empty() {
                stderr
                    .trim()
                    .lines()
                    .next()
                    .unwrap_or("pull failed")
                    .to_owned()
            } else if !stdout.trim().is_empty() {
                stdout
                    .trim()
                    .lines()
                    .next()
                    .unwrap_or("pull failed")
                    .to_owned()
            } else {
                format!("exit status {:?}", status)
            };
            Self::Failed(msg)
        }
    }
}

/// Formats a multi-repository pull report for the Output panel.
pub fn format_pull_report(root: &str, rows: &[(String, PullOutcome)]) -> String {
    let mut out = format!("=== Workspace Git Pull (--ff-only) ===\nRoot: {root}\n\n");
    if rows.is_empty() {
        out.push_str("No Git repositories found in this workspace.\n");
        return out;
    }

    let name_w = rows.iter().map(|(n, _)| n.len()).max().unwrap_or(7).max(7);
    let mut updated = 0usize;
    let mut up_to_date = 0usize;
    let mut failed = 0usize;

    for (name, outcome) in rows {
        match outcome {
            PullOutcome::UpToDate => {
                up_to_date += 1;
                out.push_str(&format!("{:<name_w$}  up to date\n", name));
            }
            PullOutcome::Updated(summary) => {
                updated += 1;
                out.push_str(&format!("{:<name_w$}  updated: {summary}\n", name));
            }
            PullOutcome::Failed(err) => {
                failed += 1;
                out.push_str(&format!("{:<name_w$}  FAILED: {err}\n", name));
            }
        }
    }

    out.push_str(&format!(
        "\nSummary: {updated} updated, {up_to_date} up to date, {failed} failed.\n"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ahead_behind_and_changes() {
        let out = "## main...origin/main [ahead 2, behind 1]\nM  src/lib.rs\n M Cargo.toml\nMM src/root.rs\n?? notes.txt\n";
        let st = parse_status(out);
        assert_eq!(st.branch, "main");
        assert_eq!(st.upstream.as_deref(), Some("origin/main"));
        assert_eq!(st.ahead, 2);
        assert_eq!(st.behind, 1);
        assert!(!st.gone);
        assert_eq!(st.staged, 2);
        assert_eq!(st.modified, 2);
        assert_eq!(st.untracked, 1);
        assert_eq!(st.sync_label(), "+2 -1");
        assert_eq!(st.changes_label(), "2 staged, 2 modified, 1 untracked");
    }

    #[test]
    fn parses_detached_head_clean() {
        let st = parse_status("## HEAD (no branch)\n");
        assert_eq!(st.branch, "HEAD (detached)");
        assert_eq!(st.upstream, None);
        assert!(st.is_clean());
        assert_eq!(st.sync_label(), "no upstream");
        assert_eq!(st.changes_label(), "clean");
    }

    #[test]
    fn parses_no_upstream_and_initial_commit() {
        let st = parse_status("## No commits yet on feat/init\n?? README.md\n");
        assert_eq!(st.branch, "feat/init");
        assert_eq!(st.upstream, None);
        assert_eq!(st.untracked, 1);

        let st_gone = parse_status("## old-branch...origin/old-branch [gone]\n");
        assert!(st_gone.gone);
        assert_eq!(st_gone.sync_label(), "upstream gone");
    }

    #[test]
    fn formats_status_and_pull_reports() {
        let status = parse_status("## main...origin/main\n");
        let table = format_status_table("/ws", &[("api".into(), Ok(status))]);
        assert!(table.contains("PROJECT"));
        assert!(table.contains("api"));
        assert!(table.contains("synced"));
        assert!(table.contains("clean"));

        let report = format_pull_report(
            "/ws",
            &[
                ("api".into(), PullOutcome::UpToDate),
                ("web".into(), PullOutcome::Updated("Fast-forward".into())),
                (
                    "bad".into(),
                    PullOutcome::Failed("fatal: not possible to fast-forward".into()),
                ),
            ],
        );
        assert!(report.contains("1 updated, 1 up to date, 1 failed"));
    }
}
