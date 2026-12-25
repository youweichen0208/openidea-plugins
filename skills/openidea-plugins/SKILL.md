---
name: openidea-plugins
description: 构建、导入或更新 OpenIDEA Wiki 与 Workspace 插件。用户要求一键安装这两个插件、拉取根仓最新代码或核对 OpenIDEA 全局开发链接时使用。
---

# OpenIDEA Plugins

在包含根 `package.json` 的 `openidea-plugins` 仓库执行。环境要求、目录规则和冲突说明见根 `README.md`；命令行为以 `scripts/` 为准。

## 安装当前版本

1. 执行 `npm run plugins:install`。完成标准是命令退出码为 0，Wiki 的插件目录和 `.oiplugin`、Workspace 的 `dist/plugin.wasm` 均已生成，输出列出两个插件的链接路径。
2. 重复执行可修复缺失链接。若命令报告同 ID 冲突，保留现有配置，先向用户展示冲突路径，再按 README 的冲突流程处理。
3. 检查两个插件的 `plugin.toml` 和 OpenIDEA `links.json`，确认源码可读取、两个目标各注册一次，且原有 `paths` 项仍保留。
4. 告知用户在 **Settings → Plugins** 中 Reload 两个插件并核对权限。完成标准是用户能在 Installed / Linked for development 中看到两个插件。

## 更新到远端最新版

1. 在根仓执行 `git pull --ff-only`。遇到本地改动或历史分叉时停止，保留现场并报告对应文件。
2. 执行 `npm run plugins:install`，按上一节验收构建和链接。
3. 用 `git status --short` 和 `git log -1 --oneline` 核对当前源码状态。完成标准是构建所用文件与根仓当前提交一致，后续源码提交和推送仅在用户明确要求时执行。

## 隔离验证

需要验证脚本但不改动日常 IDE 配置时，设置 `OPENIDEA_PLUGINS_DIR` 指向临时目录后运行相同命令。完成标准是临时 `links.json` 和两个链接通过检查，真实插件目录没有发生变化。
