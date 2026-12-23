# Workspace — OpenIDEA Plugin

Integrate multi-project workspaces directly into OpenIDEA's native **Project** panel so every project in the workspace is expandable side-by-side, and open terminals at the workspace parent directory.

## Features

- **Native Project Panel Integration**:
  - **Attach Projects to Project View (`layers` button / Project panel right-click › Workspace)**: pick one or more sibling projects to mount directly into OpenIDEA's **Project** tree as expandable roots (full native editing, LSP, Git, Find in Files).
  - **Auto-Attach on Add (`+`)**: adding a project folder via the Workspace panel automatically attaches it into the **Project** panel.
  - **Open / Manage Native Container Workspace**: open the parent directory as an OpenIDEA Container Workspace (`.openidea/workspace.json`), so every project appears in **Project** and even OpenIDEA's built-in Terminal starts in the workspace parent directory.
  - **Instant Jump / Detach**: double-click any mounted project in the Workspace sidebar to reveal and focus it directly in the **Project** panel; right-click to detach.
- **New Isolated Workspace (`Workspace: New Isolated Workspace…`)**:
  - Enter a workspace name (e.g. `taurus`) and select its projects. The plugin creates `~/.openidea/workspaces/taurus` containing `.openidea/workspace.json` and symlinks to **only** those projects, then opens it.
  - OpenIDEA's built-in `+` Terminal immediately opens with `youweichen@Mac taurus %` and `ls` lists **only** that workspace's projects.
- **Automatic Link & Built-in Terminal Sync (macOS, Linux & Windows)**:
  - Activates on startup and wakes automatically when workspaces are created, opened, trusted, or modified (`on-event:settings-changed`, `project-closed`, `files-changed`, `file-opened`).
  - Whenever projects are added/removed via **Manage Workspace…**, **Add Project Folder…**, or **Attach Projects**, automatically updates the clean `~/.openidea/workspaces/<name>` link directory (POSIX symlinks via `sh` on macOS/Linux; NTFS directory junctions via `powershell` on Windows — no Administrator privileges or Developer Mode needed) and syncs `[terminal] startDirectory` in `.openidea/settings.toml`.
  - Workspaces stored in shared folders (`~/projects`) or generic folders (`~/workspace`, `C:\Users\<user>\workspace`), including Unicode/Chinese workspace names, get a clean `<name>` prompt and isolated `ls` showing only that workspace's projects.
  - Press `⌥⇧⌘T` (`Ctrl+Alt+Shift+T`) anytime to open a fresh isolated workspace terminal tab immediately.
  - *(Enable optional `process:powershell` on Windows or `process:sh` on macOS/Linux in **Settings › Plugins › Workspace** for isolated workspace links.)*
- **Batch Git Operations**: run `git status` (with inline status in the Workspace tree + Output tab) and `git pull --ff-only` across all repositories in the workspace.

## Workspace Root Resolution

Priority order:
1. Active window is an OpenIDEA native Container Workspace (`.openidea/workspace.json`)
2. Custom workspace root pinned via **Set Workspace Root…**
3. Nearest ancestor (up to `maxLevelsUp`, stopping at `~`) containing `.openidea-workspace`
4. Fallback to the open project's direct parent directory

## Installation

### From GitHub Releases (Recommended)

1. Download the latest `youweichen.workspace-<version>.oiplugin` (e.g. `youweichen.workspace-0.1.2.oiplugin`) from the [Releases](https://github.com/youweichen0208/openidea-workspace-plugin/releases) page.
2. In OpenIDEA, open **Settings › Plugins › Install Plugin from Disk…** and select the downloaded `.oiplugin` file.
   *(Note: community packages are unsigned, so OpenIDEA will show a standard confirmation prompt before installing.)*
3. Reload or restart OpenIDEA when prompted, then enable optional **`process:powershell`** (Windows) or **`process:sh`** (macOS/Linux) in **Settings › Plugins › Workspace** (optional high-risk capabilities default to unchecked on install/upgrade).
4. In OpenIDEA **v0.1.61**, after `.openidea/settings.toml` is first synced for a new workspace, reopen the workspace window (or press `Ctrl+Alt+Shift+T` / `⌥⇧⌘T`) to open terminals directly in `~/.openidea/workspaces/<name>`; in OpenIDEA **v0.1.62+**, `.openidea/settings.toml` hot-reloads automatically. Standalone workspaces (like `D:\workspace`) also receive in-place junctions immediately so `ls` lists every project right away.

> Requires OpenIDEA **v0.1.61+** (plugin API `^1.22`).

## Development

```sh
cargo test                 # Run unit and MockHost integration tests
openidea-plugin build      # Compile wasm32-wasip2 component → dist/plugin.wasm & validate
openidea-plugin link       # Link this directory into OpenIDEA (then Settings › Plugins › Reload)
```
