# OpenIDEA Plugins

统一构建、更新并导入两个独立维护的 OpenIDEA 插件：

| 插件 | 子模块 | 插件 ID |
| --- | --- | --- |
| [OpenIDEA Wiki](https://github.com/youweichen0208/openidea-wiki) | `plugins/openidea-wiki` | `local.openidea-wiki` |
| [Workspace](https://github.com/youweichen0208/openidea-workspace-plugin) | `plugins/openidea-workspace-plugin` | `youweichen.workspace` |

聚合仓库用 Git 子模块提交号固定一套可复现的插件组合。安装脚本构建两个插件，并通过 OpenIDEA 的全局开发链接机制导入；两个插件仍在各自仓库中开发和发布。

## 发行版本

当前整体发行版本为 [**v1.0.0**](https://github.com/youweichen0208/openidea-plugins/releases/tag/v1.0.0)，包含：

| 整体版本 | OpenIDEA Wiki | Workspace |
| --- | --- | --- |
| `v1.0.0` | `0.1.0`（`45a4fb5`） | `0.4.3`（`3790def`） |

Release 同时提供 `local.openidea-wiki-0.1.0.oiplugin` 和 `youweichen.workspace-0.4.3.oiplugin` 两个安装包。需要手动安装时，下载两个文件，在 **Settings → Plugins → Install Plugin from Disk…** 中依次选择并核对权限。聚合仓库与子插件分别维护版本号；安装包和全局开发链接两种方式每次只使用一种。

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

首次获取并安装固定版本：

```sh
git clone --recurse-submodules https://github.com/youweichen0208/openidea-plugins.git
cd openidea-plugins
npm run plugins:install
```

也可以把前三行合并执行：

```sh
git clone --recurse-submodules https://github.com/youweichen0208/openidea-plugins.git && cd openidea-plugins && npm run plugins:install
```

命令会依次完成：

1. 初始化尚未检出的子模块。
2. 按锁文件安装 Wiki 依赖，构建 WASM、Web 资源及 `.oiplugin` 安装包。
3. 构建 Workspace 的 `wasm32-wasip2` release 组件并复制到 `dist/plugin.wasm`。
4. 在 OpenIDEA 插件目录的 `.linked/` 下创建两个链接，并原子更新 `links.json`。

成功后打开 **Settings → Plugins**，分别 Reload **OpenIDEA Wiki** 和 **Workspace**，再按 IDE 提示核对并授予权限。脚本不会自动重启 IDE 或代替用户确认权限。

## 更新到远端最新版

```sh
npm run plugins:update
npm run plugins:install
```

`plugins:update` 获取两个子模块的 `origin/main`，检出本地 `main` 并执行 `--ff-only` 合并。子模块存在未提交改动或历史已分叉时，命令会停止，先处理对应仓库即可。

`plugins:install` 安装子模块**当前检出的提交**：刚克隆时是聚合仓库固定的版本，执行更新后则是最新版本。更新后根仓库会出现两个子模块指针变化；确认这套组合可用后，再在聚合仓库提交指针，供下次全新克隆使用。

如需恢复聚合仓库已经固定的版本，在两个子模块没有本地改动时执行：

```sh
git submodule update --init --recursive
npm run plugins:install
```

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

代理自动执行同步、安装和验收时，使用 [OpenIDEA Plugins Skill](skills/openidea-plugins/SKILL.md)。
