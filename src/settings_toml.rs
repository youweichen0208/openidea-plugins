//! Minimal, comment-preserving updater for `[terminal] startDirectory` in `.openidea/settings.toml`.

pub const SETTINGS_FILE: &str = ".openidea/settings.toml";

/// Formats a TOML basic string with escaping for `\` and `"`.
fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Returns updated `.openidea/settings.toml` contents with `[terminal] startDirectory = "<dir>"`,
/// or `None` if `startDirectory` already has that exact value.
pub fn upsert_terminal_start_directory(existing: &str, dir: &str) -> Option<String> {
    let desired_line = format!("startDirectory = {}", toml_string(dir));

    if existing.trim().is_empty() {
        return Some(format!("[terminal]\n{desired_line}\n"));
    }

    let mut lines: Vec<String> = existing.lines().map(str::to_owned).collect();
    let had_trailing_newline = existing.ends_with('\n');

    let mut in_terminal = false;
    let mut terminal_header_idx: Option<usize> = None;
    let mut terminal_end_idx: Option<usize> = None;
    let mut start_dir_idx: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            let section = trimmed
                .split('#')
                .next()
                .unwrap_or("")
                .trim();
            if section == "[terminal]" {
                in_terminal = true;
                terminal_header_idx = Some(idx);
                continue;
            } else if in_terminal {
                terminal_end_idx = Some(idx);
                in_terminal = false;
            }
        } else if in_terminal {
            let key_part = trimmed.split('=').next().map(str::trim);
            if key_part == Some("startDirectory") {
                if trimmed == desired_line {
                    return None;
                }
                start_dir_idx = Some(idx);
            }
        }
    }

    if let Some(idx) = start_dir_idx {
        lines[idx] = desired_line;
    } else if let Some(header_idx) = terminal_header_idx {
        let insert_at = terminal_end_idx.unwrap_or(lines.len());
        // Insert before any trailing blank lines at the end of the [terminal] section.
        let mut pos = insert_at;
        while pos > header_idx + 1 && lines[pos - 1].trim().is_empty() {
            pos -= 1;
        }
        lines.insert(pos, desired_line);
    } else {
        if !lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push("[terminal]".to_owned());
        lines.push(desired_line);
    }

    let mut out = lines.join("\n");
    if had_trailing_newline || !out.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_new_settings_file_when_empty() {
        let out = upsert_terminal_start_directory("", "/Users/alice/.openidea/workspaces/taurus").unwrap();
        assert_eq!(
            out,
            "[terminal]\nstartDirectory = \"/Users/alice/.openidea/workspaces/taurus\"\n"
        );
    }

    #[test]
    fn appends_terminal_section_preserving_existing_sections() {
        let existing = "# custom\n[editor]\nfontSize = 14\n";
        let out = upsert_terminal_start_directory(existing, "/ws/taurus").unwrap();
        assert_eq!(
            out,
            "# custom\n[editor]\nfontSize = 14\n\n[terminal]\nstartDirectory = \"/ws/taurus\"\n"
        );
    }

    #[test]
    fn inserts_into_existing_terminal_section() {
        let existing = "[terminal]\nfontSize = 13\n\n[git]\nautoFetch = true\n";
        let out = upsert_terminal_start_directory(existing, "/ws/taurus").unwrap();
        assert_eq!(
            out,
            "[terminal]\nfontSize = 13\nstartDirectory = \"/ws/taurus\"\n\n[git]\nautoFetch = true\n"
        );
    }

    #[test]
    fn updates_existing_start_directory_and_is_idempotent() {
        let existing = "[terminal]\nstartDirectory = \"/old/dir\"\ntabName = \"Local\"\n";
        let updated = upsert_terminal_start_directory(existing, "/ws/taurus").unwrap();
        assert_eq!(
            updated,
            "[terminal]\nstartDirectory = \"/ws/taurus\"\ntabName = \"Local\"\n"
        );
        assert_eq!(upsert_terminal_start_directory(&updated, "/ws/taurus"), None);
    }
}
