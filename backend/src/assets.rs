use base64::{Engine, engine::general_purpose::STANDARD};
use openidea_plugin::{Error, FileKind, HttpRequest, Invocation, host};

const MAX: usize = 2 << 20;

fn image(data: Vec<u8>) -> Option<String> {
    if data.len() > MAX {
        return None;
    }
    let mime = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if data.starts_with(b"\xff\xd8\xff") {
        "jpeg"
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        "gif"
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        "webp"
    } else {
        return None;
    };
    Some(format!(
        "data:image/{mime};base64,{}",
        STANDARD.encode(data)
    ))
}

// Accept canonical DNS names only. The IDE enforces net:ask, including redirects.
pub fn remote(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !url.contains(['\\', ' '])
        && host.contains('.')
        && !host.ends_with(".local")
        && !host.ends_with(".localhost")
        && host.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && host
            .rsplit('.')
            .next()
            .unwrap()
            .bytes()
            .all(|b| b.is_ascii_lowercase())
}

fn clean(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':', '%', '?', '#'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|s| !s.is_empty() && !s.starts_with('.') && s.trim() == s && !s.ends_with('.'))
}

// Input is decoded once by the frame. Only resolve against the invoking
// editor, never another tab, the process cwd or an arbitrary project.
fn resolve(dir: &str, path: &str) -> Option<String> {
    if path.starts_with('/') {
        return None;
    }
    let mut components: Vec<_> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "." => (),
            ".." => {
                components.pop()?;
            }
            s if clean(s) => components.push(s),
            _ => return None,
        }
    }
    let path = components.join("/");
    clean(&path).then_some(path)
}

fn relative(dir: &str, path: &str) -> String {
    let a: Vec<_> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let b: Vec<_> = path.split('/').collect();
    let same = a
        .iter()
        .zip(&b[..b.len() - 1])
        .take_while(|(x, y)| x == y)
        .count();
    let prefix = if same == a.len() {
        "./".into()
    } else {
        "../".repeat(a.len() - same)
    };
    prefix + &b[same..].join("/")
}

pub fn fetch_image(url: &str) -> Result<Option<String>, Error> {
    if url.len() > 8192 || url.chars().any(char::is_control) || !remote(url) {
        return Ok(None);
    }
    let mut req = HttpRequest::get(url);
    req.timeout_ms = Some(12000);
    let res = host::fetch(&req)?;
    Ok(if res.status == 200 {
        image(res.body)
    } else {
        None
    })
}

struct Note {
    project: host::Project,
    prefix: String,
    dir: String,
}

impl Note {
    fn current(ctx: &Invocation) -> Result<Self, &'static str> {
        let project = ctx.project().ok_or("no-project")?;
        let root = project.root().map_err(|e| match e {
            Error::Denied(_) => "read-denied",
            _ => "root-unavailable",
        })?;
        // Never let a missing/relative root turn into a lookup across workspace members.
        if !root.starts_with('/')
            && !(root.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && root.get(1..3) == Some(":/"))
        {
            return Err("root-unavailable");
        }
        let prefix = format!("{}/", root.trim_end_matches('/'));
        let editor = ctx.editor().ok_or("no-editor")?.path();
        let doc = editor.strip_prefix(&prefix).ok_or("outside-project")?;
        let (dir, name) = doc.rsplit_once('/').unwrap_or(("", doc));
        // A note's location never authorizes reading its hidden siblings.
        if !clean(doc)
            || !matches!(
                name.rsplit_once('.')
                    .map(|(_, ext)| ext.to_ascii_lowercase())
                    .as_deref(),
                Some("md" | "markdown")
            )
        {
            return Err("restricted");
        }
        Ok(Self {
            project,
            prefix,
            dir: dir.to_owned(),
        })
    }

    // Host project APIs may resolve relative paths against other workspace
    // members. Bind validated input to this editor's root before any lookup.
    fn target(&self, value: &str) -> Option<String> {
        Some(format!("{}{}", self.prefix, resolve(&self.dir, value)?))
    }
}

pub fn request(ctx: &Invocation, op: &str, value: &str) -> Option<String> {
    if value.len() > 8192 || value.chars().any(char::is_control) {
        return None;
    }
    let note = Note::current(ctx);
    if op == "status" {
        let status = match note {
            Ok(_) => "ready",
            Err(reason) => reason,
        };
        let build = option_env!("OPENWIKI_BUILD_ID").unwrap_or("unversioned");
        return Some(format!("{build}:{status}"));
    }
    let note = note.ok()?;
    let project = &note.project;
    let dir = note.dir.as_str();
    let prefix = &note.prefix;
    match op {
        "open" => {
            let path = note.target(value)?;
            if project.stat(&path).ok()?.kind != FileKind::File {
                return None;
            }
            host::open_editor(&path, None).ok()?;
            Some(String::new())
        }
        "image" => {
            let path = note.target(value)?;
            if !matches!(
                path.rsplit('.').next()?.to_ascii_lowercase().as_str(),
                "png" | "gif" | "jpg" | "jpeg" | "webp"
            ) {
                return None;
            }
            image(project.read_bytes(&path).ok()?)
        }
        "next" => {
            let (date, num) = value.split_once(':')?;
            if date.len() != 10
                || !date.bytes().enumerate().all(|(i, b)| {
                    if i == 4 || i == 7 {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
            {
                return None;
            }
            let start = num.parse::<u32>().ok()?;
            if !(1..=999999).contains(&start) {
                return None;
            }
            for index in start..start + 256 {
                let name = format!("{date}-screenshot-{index:02}.png");
                let path = note.target(&name)?;
                if !project.exists(&path).ok()? {
                    return Some(name);
                }
            }
            None
        }
        "saved" => {
            let path = value.strip_prefix(prefix)?;
            if !clean(path) || !path.to_ascii_lowercase().ends_with(".png") {
                return None;
            }
            let bytes = project.read_bytes(value).ok()?;
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.len() > MAX {
                return None;
            }
            Some(format!(
                "{}\n{}",
                relative(dir, path),
                STANDARD.encode(bytes)
            ))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::{HttpResponse, mock::MockHost};
    #[test]
    fn project_paths_and_navigation() {
        let mock = MockHost::install();
        mock.open_editor("/project/notes/page.md", "markdown", "", &[]);
        let ctx = mock.invocation();
        for p in [
            "../../a",
            "/project/a",
            "//host/path",
            "%2e%2e/test",
            "C:/abc",
            "\\server",
            "x\n",
            "../.git/abc",
            "./folder//x",
            "javascript:abc",
        ] {
            assert_eq!(resolve("notes", p), None, "{p}");
        }
        assert_eq!(resolve("notes", "../文 章/a.png").unwrap(), "文 章/a.png");
        mock.add_file("notes/module.py", "good");
        assert!(request(&ctx, "open", "./missing").is_none());
        assert!(request(&ctx, "open", "./module.py").is_some());
        assert_eq!(mock.editor_text(), "good");
    }
    #[test]
    fn local_bytes_names_and_failures() {
        let mock = MockHost::install();
        mock.open_editor("/project/notes/page.md", "markdown", "", &[]);
        let ctx = mock.invocation();
        mock.add_file("notes/2026-12-20-screenshot-01.png", "");
        assert_eq!(
            request(&ctx, "next", "2026-12-20:1").unwrap(),
            "2026-12-20-screenshot-02.png"
        );
        mock.add_file_bytes("pics/a.png", b"\x89PNG\r\n\x1a\n");
        assert!(
            request(&ctx, "image", "../pics/a.png")
                .unwrap()
                .starts_with("data:image/png;")
        );
        assert!(
            request(&ctx, "saved", "/project/pics/a.png")
                .unwrap()
                .starts_with("../pics/a.png\n")
        );
        for p in [
            "/other/pics/a.png",
            "/project/../x.png",
            "/project/notes/../../x.png",
            "a.png",
        ] {
            assert!(request(&ctx, "saved", p).is_none())
        }
        assert!(image(b"<svg/>".to_vec()).is_none());
        assert!(image(vec![0; MAX + 1]).is_none());
        let _mock = mock.with_capabilities(&[]);
        assert!(request(&ctx, "image", "../pics/a.png").is_none());
    }
    #[test]
    fn hidden_paths_are_not_an_implicit_grant() {
        let mock = MockHost::install().with_capabilities(&["project.read"]);
        let ctx = mock.invocation();
        let png = b"\x89PNG\r\n\x1a\n";
        for dir in [".scratch", ".ssh", ".git", "notes/.private"] {
            let path = format!("{dir}/shot.png");
            mock.add_file_bytes(&path, png);
            mock.add_file(&path, "");
            mock.open_editor(&format!("/project/{dir}/demo.md"), "markdown", "", &[]);
            assert!(
                request(&ctx, "status", "")
                    .unwrap()
                    .ends_with(":restricted")
            );
            assert!(request(&ctx, "image", "./shot.png").is_none());
            assert!(request(&ctx, "saved", &format!("/project/{path}")).is_none());
            assert!(request(&ctx, "next", "2026-12-20:1").is_none());
            assert!(request(&ctx, "open", "./shot.png").is_none());
        }
        mock.open_editor("/project/notes/demo.md", "markdown", "", &[]);
        for path in [
            ".scratch/shot.png",
            ".ssh/id_rsa",
            ".git/config",
            "notes/.env",
            "notes/.private/shot.png",
            ".secret.png",
            "%2escratch/shot.png",
        ] {
            mock.add_file_bytes(path, png);
            mock.add_file(path, "");
            let link = format!("../{path}");
            assert!(request(&ctx, "open", &link).is_none(), "{link}");
            assert!(request(&ctx, "image", &link).is_none(), "{link}");
            assert!(
                request(&ctx, "saved", &format!("/project/{path}")).is_none(),
                "{path}"
            );
        }
    }

    #[test]
    fn lookups_use_the_editor_root_and_require_read_access() {
        let mock = MockHost::install().with_capabilities(&["project.read"]);
        mock.open_editor("/project/notes/demo.md", "markdown", "", &[]);
        let ctx = mock.invocation();
        // Absolute-only mock keys fail if the guest sends a group-relative path.
        let path = "/project/notes/2026-12-20-screenshot-01.png";
        mock.add_file(path, "");
        mock.add_file_bytes(path, b"\x89PNG\r\n\x1a\n");
        let checks = [
            ("image", "./2026-12-20-screenshot-01.png"),
            ("saved", path),
            ("next", "2026-12-20:1"),
        ];
        assert_eq!(
            request(&ctx, checks[2].0, checks[2].1).as_deref(),
            Some("2026-12-20-screenshot-02.png")
        );
        for (op, value) in checks {
            assert!(request(&ctx, op, value).is_some(), "{op}");
        }
        mock.set_project_root(Some("project"));
        assert!(
            request(&ctx, "status", "")
                .unwrap()
                .ends_with(":root-unavailable")
        );
        mock.set_project_root(Some("/project"));
        let _mock = mock.with_capabilities(&[]);
        assert!(
            request(&ctx, "status", "")
                .unwrap()
                .ends_with(":read-denied")
        );
        for (op, value) in checks {
            assert!(request(&ctx, op, value).is_none(), "{op}");
        }
        assert!(request(&ctx, "open", "./2026-12-20-screenshot-01.png").is_none());
    }

    #[test]
    fn status_is_independent_of_caller_id_and_reports_context_failures_without_paths() {
        let mock = MockHost::install().with_capabilities(&["project.read"]);
        let ctx = mock.invocation();
        let check = |status: &str| {
            let value = request(&ctx, "status", "1111111111111111").unwrap();
            assert_eq!(
                value,
                format!(
                    "{}:{status}",
                    option_env!("OPENWIKI_BUILD_ID").unwrap_or("unversioned")
                )
            );
        };
        check("no-editor");
        for path in [
            "/project/.env/demo.md",
            "/project/.git/demo.md",
            "/project/.scratch/sub/demo.md",
            "/project/.scratch/.hidden.md",
            "/project/.scratch/file.txt",
        ] {
            mock.open_editor(path, "markdown", "", &[]);
            check("restricted");
        }
        mock.open_editor("/project-other/demo.md", "markdown", "", &[]);
        check("outside-project");
        mock.open_editor("/project/.scratch/demo.md", "markdown", "", &[]);
        mock.set_project_root(None);
        check("no-project");
        mock.set_project_root(Some("/project"));
        let _mock = mock.with_capabilities(&[]);
        check("read-denied");
        for (op, value) in [
            ("next", "2026-12-20:1"),
            ("saved", "/project/.scratch/shot.png"),
            ("image", "./shot.png"),
        ] {
            assert!(request(&ctx, op, value).is_none());
        }
    }

    #[test]
    fn restricted_https() {
        for p in [
            "http://example.org/x",
            "https://127.0.0.1/a",
            "https://x.local/a",
            "https://localhost/x",
            "https://user@example.org/p",
            "https://a.b:8080/",
            "https://a.b\\@x",
        ] {
            assert!(!remote(p))
        }
        let mock = MockHost::install().with_capabilities(&["net:example.org"]);
        mock.on_fetch(|r| {
            assert_eq!(r.url, "https://example.org/a");
            Ok(HttpResponse {
                status: 200,
                headers: vec![],
                body: b"GIF89a".to_vec(),
            })
        });
        assert!(
            fetch_image("https://example.org/a")
                .unwrap()
                .unwrap()
                .starts_with("data:image/gif;")
        );
    }
}
