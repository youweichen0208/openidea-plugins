mod assets;
use openidea_plugin::views::{Body, View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Error, Invocation, NotificationAction, NotificationLevel, Plugin, host, register_plugin,
};

#[derive(Default)]
struct Wiki {
    // A web message cannot trigger a first-use net:ask prompt in API 1.5.
    // Only permission failures are eligible for an interactive command.
    waiting: std::collections::VecDeque<(String, String)>,
}

impl Plugin for Wiki {
    fn run_command(
        &mut self,
        id: &str,
        _ctx: &Invocation,
        argument: Option<&str>,
    ) -> Result<Option<String>, Error> {
        if id != "load-image" {
            return Err(Error::NotFound(id.into()));
        }
        if self.waiting.is_empty() {
            return Ok(Some(
                "请先在 Wiki 中点击未加载的 HTTPS 图片，再运行此命令。".into(),
            ));
        }
        let key = if let Some(key) = argument {
            // A stale notification must never fall through to another URL.
            key.to_owned()
        } else {
            let choices: Vec<_> = self
                .waiting
                .iter()
                .rev()
                .map(|(key, url)| {
                    openidea_plugin::PickItem::new(key, url.split('?').next().unwrap())
                })
                .collect();
            let Some(key) = host::pick("选择要加载的图片（隐藏查询参数）", &choices)?
            else {
                return Ok(None);
            };
            key
        };
        let Some(index) = self.waiting.iter().position(|(id, _)| id == &key) else {
            return Ok(None);
        };
        let url = &self.waiting[index].1;
        let Ok(Some(data)) = assets::fetch_image(url) else {
            return Ok(Some("未能加载，检查网络授权、图片大小和格式。".into()));
        };
        host::post_view_message("wiki", &format!("wiki:{key}:ok:{data}"))?;
        self.waiting.remove(index);
        Ok(None)
    }
}

fn handle_message(view: &str, text: &str) -> Result<(), Error> {
    if view == "wiki" {
        if let Some(url) = text.strip_prefix("open-url:") {
            if url.len() <= 8192
                && !url.chars().any(char::is_control)
                && (url.starts_with("http://") || url.starts_with("https://"))
            {
                return host::open_url(url);
            }
        }
    }
    Ok(())
}

impl Views for Wiki {
    fn render(&mut self, _: &str, _: Option<Viewport>, _: &Invocation) -> Result<View, Error> {
        Ok(View::new(Body::Message("Wiki".into())))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        let ViewEvent::Message(text) = event else {
            return Ok(());
        };
        let Some(msg) = text.strip_prefix("wiki:") else {
            return handle_message(view, &text);
        };
        if view != "wiki" || text.len() > 8300 {
            return Ok(());
        }
        let mut fields = msg.splitn(3, ':');
        let (Some(id), Some(op), Some(value)) = (fields.next(), fields.next(), fields.next())
        else {
            return Ok(());
        };
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(());
        }
        if op == "cancel" {
            self.waiting.retain(|(key, _)| key != id);
            return Ok(());
        }
        let reply = if matches!(op, "remote" | "retry") {
            if self.waiting.iter().any(|(key, _)| key == id) {
                return Ok(());
            }
            match assets::fetch_image(value) {
                Ok(Some(data)) => format!("ok:{data}"),
                Err(Error::Denied(_)) => {
                    if self.waiting.len() >= 32 {
                        self.waiting.pop_front();
                    }
                    self.waiting.push_back((id.to_owned(), value.to_owned()));
                    if op == "retry" {
                        // Only a user action in the host can run the interactive
                        // command. Search remains usable if notifications fail.
                        let domain = value[8..].split(['/', '?', '#']).next().unwrap();
                        let action = NotificationAction::new("请求加载", "load-image").argument(id);
                        let _ = host::notify_with_actions(
                            NotificationLevel::Info,
                            "OpenWiki 网络图片",
                            &format!(
                                "向 {domain} 请求这张图片？地址可能包含查询参数，授权由 IDE 管理。"
                            ),
                            &[action],
                        );
                    }
                    "denied".into()
                }
                _ => "error".into(),
            }
        } else {
            assets::request(ctx, op, value)
                .map(|v| format!("ok:{v}"))
                .unwrap_or_else(|| "error".into())
        };
        host::post_view_message(view, &format!("wiki:{id}:{reply}"))
    }
}

register_plugin!(Wiki, views);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn network_command_retries_only_selected_pending_request() {
        let mock = MockHost::install().with_capabilities(&["net:example.org"]);
        let mut wiki = Wiki::default();
        let ctx = mock.invocation();
        let id = "0123456789abcdef0123456789abcdef";
        mock.on_fetch(|_| Err(Error::Denied("blocked".into())));
        wiki.handle(
            "wiki",
            ViewEvent::Message(format!("wiki:{id}:remote:https://example.org/a.png")),
            &ctx,
        )
        .unwrap();
        assert_eq!(mock.view_messages()[0].1, format!("wiki:{id}:denied"));
        assert!(mock.notifications_with_actions().is_empty());
        mock.answer_next_prompt(None);
        wiki.run_command("load-image", &ctx, None).unwrap();
        assert_eq!(wiki.waiting.len(), 1);
        mock.on_fetch(|_| {
            Ok(openidea_plugin::HttpResponse {
                status: 200,
                headers: vec![],
                body: b"GIF89a".to_vec(),
            })
        });
        mock.answer_next_prompt(Some(&[id]));
        wiki.run_command("load-image", &ctx, None).unwrap();
        assert!(
            mock.view_messages()
                .last()
                .unwrap()
                .1
                .starts_with(&format!("wiki:{id}:ok:data:image/gif;"))
        );
        assert!(wiki.waiting.is_empty());
    }

    #[test]
    fn notification_is_explicit_scoped_and_cancellable() {
        let mock = MockHost::install().with_capabilities(&["net:example.org"]);
        let ctx = mock.invocation();
        let mut wiki = Wiki::default();
        let a = "a".repeat(32);
        let b = "b".repeat(32);
        mock.on_fetch(|_| Err(Error::Denied("blocked".into())));
        for key in [&a, &b] {
            wiki.handle(
                "wiki",
                ViewEvent::Message(format!(
                    "wiki:{key}:retry:https://example.org/{key}.png?secret"
                )),
                &ctx,
            )
            .unwrap();
        }
        let notices = mock.notifications_with_actions();
        assert_eq!(notices.len(), 2);
        assert!(!format!("{notices:?}").contains("secret"));
        let action = &notices[0].actions[0];
        assert_eq!(action.command, "load-image");
        assert_eq!(action.argument.as_deref(), Some(a.as_str()));
        wiki.handle(
            "wiki",
            ViewEvent::Message(format!("wiki:{b}:cancel:1")),
            &ctx,
        )
        .unwrap();
        mock.on_fetch(move |r| {
            assert_eq!(r.url, format!("https://example.org/{a}.png?secret"));
            Ok(openidea_plugin::HttpResponse {
                status: 200,
                headers: vec![],
                body: b"GIF89a".to_vec(),
            })
        });
        wiki.run_command("load-image", &ctx, Some(&b)).unwrap();
        assert_eq!(wiki.waiting.len(), 1);
        wiki.run_command("load-image", &ctx, action.argument.as_deref())
            .unwrap();
        assert!(wiki.waiting.is_empty());
        mock.on_fetch(|_| {
            Ok(openidea_plugin::HttpResponse {
                status: 404,
                headers: vec![],
                body: vec![],
            })
        });
        wiki.handle(
            "wiki",
            ViewEvent::Message(format!("wiki:{b}:retry:https://example.org/x")),
            &ctx,
        )
        .unwrap();
        assert!(wiki.waiting.is_empty());
        assert_eq!(mock.notifications_with_actions().len(), 2);
    }

    #[test]
    fn only_safe_messages_for_wiki_reach_the_host() {
        let mock = MockHost::install();
        for (view, msg) in [
            ("wiki", "open-url:https://example.com/a"),
            ("other", "open-url:https://example.org"),
            ("wiki", "open-url:file:///etc/passwd"),
            ("wiki", "hello"),
            ("wiki", "open-url:https://example.com/\n"),
        ] {
            handle_message(view, msg).unwrap();
        }
        handle_message(
            "wiki",
            &format!("open-url:https://example.com/{}", "a".repeat(8192)),
        )
        .unwrap();
        assert_eq!(mock.opened_urls(), ["https://example.com/a"]);
    }
}
