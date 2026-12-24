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
            let section = trimmed.split('#').next().unwrap_or("").trim();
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

/// Parses `[terminal] startDirectory` from `.openidea/settings.toml`, if present.
pub fn read_terminal_start_directory(existing: &str) -> Option<String> {
    let mut in_terminal = false;
    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            let section = trimmed.split('#').next().unwrap_or("").trim();
            in_terminal = section == "[terminal]";
            continue;
        }
        if !in_terminal || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=')
            && k.trim() == "startDirectory"
        {
            return parse_toml_string(v.trim());
        }
    }
    None
}

/// Removes `startDirectory` from `[terminal]` in `.openidea/settings.toml`.
/// Returns `Some(updated)` if a `startDirectory` line was removed, or `None` if unchanged.
pub fn remove_terminal_start_directory(existing: &str) -> Option<String> {
    if existing.trim().is_empty() {
        return None;
    }

    let mut lines: Vec<String> = existing.lines().map(str::to_owned).collect();
    let mut in_terminal = false;
    let mut header_idx: Option<usize> = None;
    let mut section_end: Option<usize> = None;
    let mut start_dir_idx: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            let section = trimmed.split('#').next().unwrap_or("").trim();
            if section == "[terminal]" {
                in_terminal = true;
                header_idx = Some(idx);
                continue;
            } else if in_terminal {
                section_end = Some(idx);
                in_terminal = false;
            }
        } else if in_terminal && !trimmed.starts_with('#') {
            if let Some((k, _)) = trimmed.split_once('=')
                && k.trim() == "startDirectory"
            {
                start_dir_idx = Some(idx);
            }
        }
    }

    let idx = start_dir_idx?;
    lines.remove(idx);

    if let Some(h_idx) = header_idx {
        let end = section_end
            .map(|e| e.saturating_sub(1))
            .unwrap_or(lines.len());
        if h_idx < idx && h_idx + 1 <= end && end <= lines.len() {
            let has_remaining_body = lines[h_idx + 1..end].iter().any(|l| !l.trim().is_empty());
            if !has_remaining_body {
                lines.remove(h_idx);
                while h_idx > 0
                    && h_idx - 1 < lines.len()
                    && lines[h_idx - 1].trim().is_empty()
                    && (h_idx >= lines.len() || lines[h_idx].trim().is_empty())
                {
                    lines.remove(h_idx - 1);
                }
            }
        }
    }

    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return Some(String::new());
    }
    let mut out = lines.join("\n");
    out.push('\n');
    Some(out)
}

fn parse_toml_string(raw: &str) -> Option<String> {
    if let Some(rest) = raw.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
        None
    } else if let Some(rest) = raw.strip_prefix('\'') {
        let end = rest.find('\'')?;
        Some(rest[..end].to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_new_settings_file_when_empty() {
        let out = upsert_terminal_start_directory("", "/Users/alice/.openidea/workspaces/taurus")
            .unwrap();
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
        assert_eq!(
            upsert_terminal_start_directory(&updated, "/ws/taurus"),
            None
        );
    }

    #[test]
    fn reads_and_removes_windows_escaped_start_directory() {
        let win_dir = r"C:\Users\alice\.openidea\workspaces\测试";
        let toml = upsert_terminal_start_directory("", win_dir).unwrap();
        assert_eq!(
            read_terminal_start_directory(&toml).as_deref(),
            Some(win_dir)
        );
        assert_eq!(remove_terminal_start_directory(&toml).as_deref(), Some(""));

        let mixed = "[editor]\nfontSize = 14\n\n[terminal]\nfontSize = 13\nstartDirectory = \"C:\\\\Users\\\\alice\\\\.openidea\\\\workspaces\\\\ws\"\n";
        assert_eq!(
            read_terminal_start_directory(mixed).as_deref(),
            Some(r"C:\Users\alice\.openidea\workspaces\ws")
        );
        assert_eq!(
            remove_terminal_start_directory(mixed).as_deref(),
            Some("[editor]\nfontSize = 14\n\n[terminal]\nfontSize = 13\n")
        );
    }
}
