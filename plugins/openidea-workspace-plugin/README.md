# Workspace — OpenIDEA Plugin

Manage all isolated multi-project workspaces and their projects from OpenIDEA's native **Workspace** sidebar, refresh Git status, and pull the latest changes across workspace projects.

## Features

- **Select / Switch Workspace**: click a workspace only to expand or collapse its projects. To make a workspace current, synchronize its terminal directory, and open it in the current window's Project panel, right-click it and confirm **Switch Workspace…**. Only the workspace actually open in the current window is marked **Current**.
- **New / Delete Workspace**: right-click the sidebar's empty area to create a workspace, or right-click a workspace to delete it. Creation starts with an empty project list, automatically generates a lightweight `AGENTS.md` and `.agents/` scaffold (configurable via `autoScaffoldAgentsMd`, enabled by default), and does not switch the current project window; add projects afterwards through the workspace's right-click menu. Deletion requires confirmation.
- **Initialize `AGENTS.md` Scaffold**: right-click any existing workspace and choose **Initialize AGENTS.md Scaffold** (or run **Workspace: Initialize AGENTS.md Scaffold…**) to add any missing `AGENTS.md` or `.agents/` template files without overwriting customized files.
- **Add / Remove Project**: right-click a workspace to add a project folder directly, or right-click a project to remove it from its owning workspace. The workspace manifest and project links are updated together. For the active workspace, OpenIDEA's native Project panel is updated through native workspace actions as well.
- **Refresh Status**: run Git status across the selected workspace's repositories and show each repository's branch and working-tree summary inline. Start, progress, success, and failure notifications keep the current operation clear; the full report is available in **Output › Workspace**.
- **Pull Latest Changes**: run `git pull --ff-only` across the selected workspace's repositories after confirmation. Progress and result notifications distinguish updated, already up-to-date, and failed repositories, including an explicit message when every repository is up to date; the full summary is available in **Output › Workspace**.

The sidebar lists only managed workspaces, with their projects nested beneath them. When there are more than 12 projects in total, workspaces start collapsed; manual expansion and collapse choices are preserved across refreshes. It focuses on workspace names, project names, project counts, and Git status. Workspaces use `.openidea/workspace.json` with project symlinks on macOS/Linux or directory junctions on Windows.

Managed workspaces are stored under `~/.openidea/workspaces/<name>` by default. Deleting a workspace removes only its managed project links, manifest, and empty directories. Original projects and additional metadata are never deleted; preserved content may leave the workspace directory in place.

## Using `AGENTS.md` with Managed Workspaces

Because a managed workspace preserves real files alongside project links, the plugin automatically scaffolds a lightweight, workspace-scoped `AGENTS.md` and `.agents/` structure directly inside `~/.openidea/workspaces/<name>` whenever you create a workspace (toggleable via **Settings › Workspace › Auto-generate AGENTS.md scaffold for new workspaces**, enabled by default), without touching any member repository's version control.

### Generated Layout

```text
~/.openidea/workspaces/<name>/
├── AGENTS.md                         # Lightweight workspace router (~40–80 lines)
├── .agents/
│   ├── repos/                        # Per-repo high-level guides (<repo>.md, outside repo VCS)
│   ├── cross-repo/                   # Optional complex cross-repo flow notes
│   ├── templates/                    # Reusable scaffolds for code repos and notes
│   └── workflows/bootstrap-agents.md # On-demand initialization & refresh instructions
├── <repo-a>/                         # Project link (unmodified Git working tree)
└── <notes>/                          # Optional knowledge base (read-only + scratch dir)
```

### Workflow

1. **Create a workspace and add projects** — creating a workspace automatically generates `AGENTS.md` and `.agents/` with the workspace name pre-filled. For existing workspaces, right-click the workspace and click **Initialize AGENTS.md Scaffold** (existing files are always preserved).
2. **Add your repositories (and optional knowledge base)** — link member folders into the workspace through the sidebar.
3. **Bootstrap with your coding agent** — ask the agent to read the workspace `AGENTS.md`, inventory the workspace members, draft concise per-project guides under `.agents/repos/<repo>.md`, and summarize routing and macro cross-repo relationships back into the root `AGENTS.md`.

### Guidelines

- **Keep member VCS clean**: Store per-repo guides under `.agents/repos/<repo>.md` by default so member repositories remain untouched. If you place an `AGENTS.md` inside a repository root for standalone use, exclude it locally via `.git/info/exclude` instead of modifying shared `.gitignore` files.
- **Document direction, not fast-changing details**: Capture stable orientation — repository boundaries, architectural layers, how to navigate the codebase, primary verification entry points, and macro upstream/downstream relationships. Let the agent read current source files for implementation details.
- **Use progressive disclosure**: Keep the root `AGENTS.md` compact as a routing table; load per-repo guides, knowledge-base rules (read-only by default with an explicit buffer folder such as `agent-notes/` for agent drafts), and bootstrap workflows only when relevant.

## Installation

1. Download `youweichen.workspace-1.0.1.oiplugin` from [Releases](https://github.com/youweichen0208/openidea-plugins/releases).
2. In OpenIDEA, open **Settings › Plugins › Install Plugin from Disk…** and select the package.
3. Review the requested capabilities and reload the plugin when prompted.

Requires OpenIDEA **v0.1.61+** (plugin API `^1.22`).

## Development

```sh
cargo test                 # Run unit and MockHost integration tests
openidea-plugin build      # Compile wasm32-wasip2 component → dist/plugin.wasm & validate
openidea-plugin link       # Link this directory into OpenIDEA (then Settings › Plugins › Reload)
```
