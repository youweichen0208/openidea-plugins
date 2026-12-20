# OpenIDEA Wiki

在 OpenIDEA 里像编辑文档一样写本地 Markdown。可以一边看源码，一边在另一个编辑器分栏里记笔记。插件不依赖 Pi、模型服务、云账号或本地服务器。

![OpenIDEA Wiki 的目录、行内高亮和 Python 代码块](docs/editor.png)

## 先试一篇笔记

本地构建后有三个入口。

| 用途 | 入口 |
| --- | --- |
| 直接体验 | 在浏览器打开 `dist/preview.html`。左下角依次是新建、打开、下载和切换主题。预览里按 ⌘S 或 Ctrl+S 下载副本。 |
| 在 macOS 上开发 | 运行 `npm run dev`。它会创建练习项目 `.scratch/notes`，把插件仅链接到这个项目，并请求 OpenIDEA 打开 `python.md`。 |
| 在自己的项目使用 | 打开 OpenIDEA 的 **Settings → Plugins → 齿轮 → Install Plugin from Package File…**，选择 `dist/local.openidea-wiki-0.1.0.oiplugin`，核对 ID 后确认。 |

练习项目用的是 [Python 笔记](examples/python.md) 和 [配套源码](examples/module.py) 的副本。再次启动保留你的修改。新启动的 OpenIDEA 使用 `.scratch/dev` 下的独立配置。已有实例会接管打开请求。首次使用项目插件时，在受信任的练习项目里打开 **Settings → Plugins → Installed → OpenIDEA Wiki**，按 OpenIDEA 的提示确认。未修改全局插件列表或授权文件。

在 IDE 中重新打开 `python.md`。如果文件已在源码标签页打开，可以用 **Open With → Wiki 文档**。将 `module.py` 放在另一个分栏即可对照阅读。正文改动同步到 OpenIDEA 的共享文档，**⌘S / Ctrl+S** 由 IDE 保存当前文件，未保存标记与关闭提醒也由 IDE 管理。

安装包是本地构建的未签名插件，ID 为 `local.openidea-wiki`。声明类型为 `customEditors`，默认匹配 `*.md` 和 `*.markdown`。它没有申请目录读写、命令执行、网络或剪贴板权限。安装版和练习项目的开发版使用同一个 ID，建议每次只启用其中一个。

## 编辑

- 输入 `/` 打开命令菜单。支持中英文筛选，例如 `/h2`、`/代码` 和 `/待办`。↑ ↓ 选择，Enter 或 Tab 确认，Esc 关闭。代码块、行内代码和链接内不会自动弹出。
- 选中文字后可加粗、斜体、下划线、删除线、标记颜色、转成行内代码或插入链接。高亮旁的小箭头可以切换五种颜色。
- 在行首输入 `# ` 至 `###### `、`- `、`1. ` 或 `> `。输入三个反引号和语言名后按回车进入代码块。代码块里按 Tab 插入四个空格，⌘Enter / Ctrl+Enter 返回正文。
- 输入 `**粗体**`、`~~删除线~~`、`==重点==` 或用单个反引号包住行内代码。退格可撤销刚发生的自动转换。
- 在空白段落粘贴含标题、列表、引用、围栏或表格的 Markdown，会转换成文档块。粘贴到代码块会保留原文。
- 点击待办复选框即可保存为 `- [x]`。表格内按 Tab 或 Shift+Tab 切换单元格，最后一格按 Tab 追加一行。
- 图片可用 `/image` 选择，也可直接粘贴。仅嵌入不超过 2 MiB 的 PNG、JPEG、GIF 或 WebP。已有的相对路径和网络图片显示占位文字，不主动读取其他文件或下载资源。视频和文件通过 `/file` 插入相对路径或网址链接。
- 目录根据文件名和标题生成。点击标题跳转，编辑标题后目录同步更新。小于 900 px 的分屏默认收起目录。明暗主题跟随 IDE。

| 快捷键 | 操作 |
| --- | --- |
| ⌘ / Ctrl + B、I、U | 粗体、斜体、下划线 |
| ⌘ / Ctrl + K | 添加或修改链接 |
| ⌘ / Ctrl + Shift + H、X | 高亮、删除线 |
| ⌘ / Ctrl + Z、Shift + ⌘ / Ctrl + Z | 撤销、重做 |
| ⌘ / Ctrl + Alt + 0 至 4 | 正文或一至四级标题 |

## 文件和兼容性

未编辑的文档保持原文。插件按顶层内容块保留源码，修改某一块时会按 Markdown 规则重新编码该块，列表、空行、转义和围栏写法可能变化。行内高亮和下划线写成 `<mark>`、`<u>`，彩色高亮沿用旧 Wiki 的限定颜色。支持读取 `[[目标|别名]]` 并保留目标。链接可编辑，跨文件跳转、自动摘录源码、云端协作和附件上传未接入。

普通 HTML 和 YAML 文件头以可编辑的源码显示。编辑器不会执行文档中的脚本。复杂 HTML、扩展语法及特殊表格建议使用 IDE 的文本编辑器检查源码。外部修改到达且本地还有待同步的草稿时，插件会暂停写入。请先点 **另存草稿**，再决定是否重新读取最新版本。

## 本地开发

需要 Node.js 22.19 以上、npm、`zip` 和 `unzip`。开发启动脚本默认使用 `/Applications/OpenIDEA.app`，可通过 `OPENIDEA_BIN` 指定可执行文件。按 OpenIDEA 0.1.42 的插件 API 1.5 构建。

```sh
npm run check:lockfile
npm ci
npm run build
npm run dev
```

改动后再次执行 `npm run build`，在插件详情中点 **Reload**。修改开发版前请先保存当前笔记。只创建练习项目可在构建后运行 `node scripts/dev.mjs --prepare`。

```sh
npm run typecheck
npm test
npx playwright-core install webkit
npm run test:browser
npm run check
```

浏览器测试需要本机 Chrome 和 Playwright WebKit，可通过 `CHROME_CHANNEL` 指定 Chrome 通道。`npm run check` 运行依赖锁检查、类型检查、构建、单元测试和浏览器测试。截图保存在 `test-results/`。测试加载 OpenIDEA 的[原版通信脚本和沙箱策略](tests/fixtures/openidea/README.md)，用测试宿主模拟文档版本、文件选择和保存，并对临时文件重新读取。它不操作日常 IDE 窗口。

- `src/schema.ts`、`src/parse.ts`、`src/markdown.ts` 管理文档结构和源码回写。
- `src/main.ts` 和 `src/session.ts` 管理编辑器、OpenIDEA 版本同步与冲突处理。
- `src/commands.ts`、`src/slash.ts`、`src/format.ts`、`src/code.ts` 和 `src/outline.ts` 负责编辑交互。
- `scripts/build.mjs` 生成插件目录、安装包和离线预览。依赖许可随包放在 `web/THIRD_PARTY_NOTICES.txt`，仅测试使用的 OpenIDEA 代码附有独立的 LICENSE 和 NOTICE。
