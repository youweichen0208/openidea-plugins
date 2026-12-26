# OpenIDEA Plugins

统一开发、构建并导入两个 OpenIDEA 插件：

| 插件 | 源码目录 | 插件 ID |
| --- | --- | --- |
| OpenIDEA Wiki | `plugins/openidea-wiki` | `local.openidea-wiki` |
| Workspace | `plugins/openidea-workspace-plugin` | `youweichen.workspace` |

两个插件的全部源码和提交历史都由当前仓库管理。两个插件不再保留各自独立版本号，统一使用当前仓库的发行版本号；根仓提交固定一套完整、可复现的插件源码。

## 发行版本

当前统一发行版本为 [**v1.0.1**](https://github.com/youweichen0208/openidea-plugins/releases/tag/v1.0.1)，包含：

| 统一版本 | OpenIDEA Wiki | Workspace |
| --- | --- | --- |
| `v1.0.1` | `1.0.1` | `1.0.1` |

Release 同时提供 `local.openidea-wiki-1.0.1.oiplugin` 和 `youweichen.workspace-1.0.1.oiplugin` 两个安装包。其中 Workspace `1.0.1` 在新建工作区时会自动生成轻量级 `AGENTS.md` 与 `.agents/` 模板骨架（不侵入各代码仓 VCS，旧工作区也可通过右键菜单 **Initialize AGENTS.md Scaffold** 补齐，可在插件设置 `autoScaffoldAgentsMd` 中开关）。需要手动安装时，下载两个文件，在 **Settings → Plugins → Install Plugin from Disk…** 中依次选择并核对权限。安装包和全局开发链接两种方式每次只使用一种。

## 环境要求

- OpenIDEA **0.1.61+**。
- Git、Node.js **22.19+**、npm、`zip`、`unzip`。
- Rust stable、rustup 和 `wasm32-wasip2` target。

安装 Rust 后补齐编译目标：

```sh
rustup target add wasm32-wasip2
```

脚本会自动把 `~/.cargo/bin` 加入子进程 PATH。聚合仓库自身没有 npm 依赖，无需执行根目录的 `npm install`。

## 一键导入

首次获取并安装当前版本：

```sh
git clone https://github.com/youweichen0208/openidea-plugins.git
cd openidea-plugins
npm run plugins:install
```

命令会依次完成：

1. 检查两个插件的源码清单。
2. 按锁文件安装 Wiki 依赖，构建 WASM、Web 资源及 `.oiplugin` 安装包。
3. 构建 Workspace 的 `wasm32-wasip2` release 组件并复制到 `dist/plugin.wasm`。
4. 在 OpenIDEA 插件目录的 `.linked/` 下创建两个链接，并原子更新 `links.json`。

成功后打开 **Settings → Plugins**，分别 Reload **OpenIDEA Wiki** 和 **Workspace**，再按 IDE 提示核对并授予权限。脚本不会自动重启 IDE 或代替用户确认权限。

## 更新到远端最新版

```sh
git pull --ff-only
npm run plugins:install
```

`git pull --ff-only` 一次更新两个插件的完整源码。根仓存在本地改动或历史已分叉时，先处理对应改动，再执行更新和安装。

日常开发直接在两个插件目录中修改源码，测试通过后从根仓提交。全新克隆检出的就是根仓提交对应的完整版本组合，无需额外初始化。

## 插件目录与冲突

默认插件目录：

| 平台 | 目录 |
| --- | --- |
| macOS | `~/Library/Application Support/ai.l0ng.openidea/plugins` |
| Linux | `${XDG_DATA_HOME:-~/.local/share}/ai.l0ng.openidea/plugins` |
| Windows | `%APPDATA%/ai.l0ng.openidea/plugins` |

可用 `OPENIDEA_PLUGINS_DIR` 指定其他目录，例如先在隔离目录验证：

```sh
OPENIDEA_PLUGINS_DIR=/tmp/openidea-plugins npm run plugins:install
```

脚本保留 `links.json` 里的其他插件，重复执行不会重复注册。如果同一插件 ID 已有正式安装目录，或 `.linked/<id>` 指向其他构建，脚本会在写入配置前停止并显示冲突路径。卸载同 ID 的正式包或处理旧链接后，再重新执行安装命令；安装包和全局开发版不要同时启用。

## 构建产物

- Wiki：`plugins/openidea-wiki/dist/openidea-wiki/` 和 `plugins/openidea-wiki/dist/local.openidea-wiki-<version>.oiplugin`。
- Workspace：`plugins/openidea-workspace-plugin/dist/plugin.wasm`，链接目标是整个 `plugins/openidea-workspace-plugin/` 目录。

代理自动执行构建、安装和验收时，使用 [OpenIDEA Plugins Skill](skills/openidea-plugins/SKILL.md)。
