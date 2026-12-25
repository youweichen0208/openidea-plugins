use std::fmt::Write;

pub struct ProjectRow {
    pub key: String,
    pub name: String,
    pub detail: Option<String>,
    pub editable: bool,
}

pub struct WorkspaceRow {
    pub key: String,
    pub name: String,
    pub detail: String,
    pub expanded: bool,
    pub selected: bool,
    pub current: bool,
    pub editable: bool,
    pub projects: Vec<ProjectRow>,
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn folder_icon() -> &'static str {
    r#"<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M2.5 5.5h5l1.5 2h8.5v8h-15z" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/></svg>"#
}

pub fn render(workspaces: &[WorkspaceRow]) -> String {
    let mut rows = String::new();
    for workspace in workspaces {
        let chevron = if workspace.expanded { "▾" } else { "▸" };
        let editable = if workspace.editable { "1" } else { "0" };
        let class = if workspace.selected {
            "workspace-row selected"
        } else {
            "workspace-row"
        };
        let current = if workspace.current {
            "<span class=\"current\">Current</span>"
        } else {
            ""
        };
        write!(
            rows,
            r#"<section><div class="{}" data-key="{}" data-editable="{}" role="button" tabindex="0" aria-expanded="{}" aria-current="{}"><span class="chevron">{}</span>{}<span class="name">{}</span>{}<span class="detail">{}</span></div>"#,
            class,
            escape(&workspace.key),
            editable,
            workspace.expanded,
            workspace.current,
            chevron,
            folder_icon(),
            escape(&workspace.name),
            current,
            escape(&workspace.detail),
        )
        .unwrap();
        if workspace.expanded {
            rows.push_str(r#"<div class="projects">"#);
            for project in &workspace.projects {
                let editable = if project.editable { "1" } else { "0" };
                write!(
                    rows,
                    r#"<div class="project-row" data-key="{}" data-editable="{}" role="listitem">{}<span class="name">{}</span>"#,
                    escape(&project.key),
                    editable,
                    folder_icon(),
                    escape(&project.name),
                )
                .unwrap();
                if let Some(detail) = &project.detail {
                    write!(rows, r#"<span class="detail">{}</span>"#, escape(detail)).unwrap();
                }
                rows.push_str("</div>");
            }
            rows.push_str("</div>");
        }
        rows.push_str("</section>");
    }

    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>
:root {{ color-scheme: light dark; }}
* {{ box-sizing: border-box; }}
html,body {{ margin:0; min-height:100%; background:transparent; color:var(--openidea-fg); font-family:var(--openidea-font-ui); font-size:var(--openidea-font-size); }}
body {{ overflow:auto; }}
#tree {{ min-height:100vh; padding:4px 0 32px; }}
.workspace-row,.project-row {{ display:flex; align-items:center; gap:6px; min-width:0; height:30px; padding:3px 10px; border-radius:5px; cursor:default; outline:none; }}
.workspace-row {{ margin:0 4px; }}
.project-row {{ margin-left:27px; padding-left:12px; }}
.workspace-row:hover,.project-row:hover {{ background:var(--openidea-bg-hover); }}
.workspace-row.selected {{ background:var(--openidea-bg-hover); color:var(--openidea-fg-strong); }}
.workspace-row:focus-visible {{ box-shadow:inset 0 0 0 1px var(--openidea-focus-ring); }}
svg {{ width:16px; height:16px; flex:none; color:var(--openidea-fg-muted); }}
.chevron {{ width:12px; flex:none; color:var(--openidea-fg-muted); text-align:center; }}
.name {{ min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }}
.detail {{ min-width:0; margin-left:auto; padding-left:8px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:var(--openidea-fg-muted); }}
.current {{ flex:none; color:var(--openidea-fg-muted); }}
.projects {{ margin:0; }}
#context-menu {{ position:fixed; z-index:10; min-width:176px; padding:4px; border:1px solid var(--openidea-border); border-radius:8px; background:var(--openidea-bg-elevated); box-shadow:0 8px 24px #0002; }}
#context-menu[hidden] {{ display:none; }}
#context-menu button {{ display:block; width:100%; padding:7px 10px; border:0; border-radius:5px; background:transparent; color:var(--openidea-fg-strong); font:inherit; text-align:left; cursor:pointer; }}
#context-menu button:hover,#context-menu button:focus-visible {{ background:var(--openidea-bg-hover); outline:none; }}
#context-menu button.danger {{ color:var(--openidea-danger); }}
</style></head><body><main id="tree" role="list" aria-label="Workspaces">{rows}</main><div id="context-menu" role="menu" hidden></div><script>
const tree=document.getElementById('tree');
const menu=document.getElementById('context-menu');
let contextKey='';
function hideMenu(){{menu.hidden=true;}}
function showMenu(event,entries){{
  event.preventDefault();
  menu.replaceChildren();
  for(const entry of entries){{
    const button=document.createElement('button');
    button.type='button';button.textContent=entry.label;button.dataset.action=entry.action;
    if(entry.danger)button.className='danger';
    menu.appendChild(button);
  }}
  menu.hidden=false;
  const left=Math.max(4,Math.min(event.clientX,window.innerWidth-menu.offsetWidth-4));
  const top=Math.max(4,Math.min(event.clientY,window.innerHeight-menu.offsetHeight-4));
  menu.style.left=left+'px';menu.style.top=top+'px';
  menu.querySelector('button')?.focus();
}}
function send(action,key){{openidea.postMessage(JSON.stringify({{action,key}}));hideMenu();}}
tree.addEventListener('click',event=>{{
  const row=event.target.closest('.workspace-row');
  if(row)send('toggle',row.dataset.key);
}});
tree.addEventListener('keydown',event=>{{
  const row=event.target.closest('.workspace-row');
  if(row&&(event.key==='Enter'||event.key===' ')){{event.preventDefault();send('toggle',row.dataset.key);}}
}});
tree.addEventListener('contextmenu',event=>{{
  event.preventDefault();
  const project=event.target.closest('.project-row[data-editable="1"]');
  if(project){{showMenu(event,[{{action:'remove',label:'Remove Project from Workspace',danger:true}}]);contextKey=project.dataset.key;return;}}
  const workspace=event.target.closest('.workspace-row[data-editable="1"]');
  if(workspace){{showMenu(event,[{{action:'switch',label:'Switch Workspace…'}},{{action:'add',label:'Add Project to Workspace'}},{{action:'scaffold',label:'Initialize AGENTS.md Scaffold'}},{{action:'delete',label:'Delete Workspace',danger:true}}]);contextKey=workspace.dataset.key;return;}}
  if(!event.target.closest('.workspace-row,.project-row')){{contextKey='';showMenu(event,[{{action:'new',label:'New Workspace'}}]);}}
}});
menu.addEventListener('click',event=>{{const button=event.target.closest('button[data-action]');if(button)send(button.dataset.action,contextKey);}});
document.addEventListener('click',event=>{{if(!menu.contains(event.target))hideMenu();}});
document.addEventListener('keydown',event=>{{if(event.key==='Escape')hideMenu();}});
window.addEventListener('blur',hideMenu);
document.addEventListener('contextmenu',event=>event.preventDefault());
</script></body></html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_nested_rows_and_escapes_content() {
        let html = render(&[WorkspaceRow {
            key: "root:/ws/<one>".into(),
            name: "A & B".into(),
            detail: "1 project".into(),
            expanded: true,
            selected: true,
            current: true,
            editable: true,
            projects: vec![ProjectRow {
                key: "managed:[\"/ws\"]".into(),
                name: "<script>".into(),
                detail: Some("main · clean".into()),
                editable: true,
            }],
        }]);

        assert!(html.contains("A &amp; B"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("class=\"workspace-row selected\""));
        assert!(html.contains("aria-current=\"true\""));
        assert!(html.contains(">Current</span><span class=\"detail\">1 project</span>"));
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("action:'new'"));
        assert!(html.contains("action:'switch'"));
        assert!(html.contains("action:'add'"));
        assert!(html.contains("action:'scaffold'"));
        assert!(html.contains("action:'delete'"));
        assert!(html.contains("action:'remove'"));
    }
}
