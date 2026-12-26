# OpenIDEA Wiki

在 OpenIDEA 里像编辑文档一样写本地 Markdown。可以一边看源码，一边在另一个编辑器分栏里记笔记。插件不依赖 Pi、模型服务、云账号或本地服务器。

![OpenIDEA Wiki 的目录、行内高亮和 Python 代码块](docs/editor.png)

## 先试一篇笔记

按用途选择入口。

| 用途 | 入口 |
| --- | --- |
| 直接体验 | 在浏览器打开 `dist/preview.html`。左下角依次是新建、打开、下载和切换主题。预览里按 ⌘S 或 Ctrl+S 下载副本。 |
| 在 macOS 上开发 | 运行 `npm run link:global` 构建并为当前用户的所有项目链接 Wiki。运行 `npm run dev` 还会创建练习项目 `.scratch/notes`，并请求 OpenIDEA 打开 `python.md`。 |
| 安装打包版 | 打开 OpenIDEA 的 **Settings → Plugins → 齿轮 → Install Plugin from Package File…**，选择 `dist/local.openidea-wiki-1.0.2.oiplugin`，核对 ID 后确认。 |

练习项目用的是 [Python 笔记](examples/python.md) 和 [配套源码](examples/module.py) 的副本。再次启动保留你的修改。首次链接后，打开 **Settings → Plugins → Installed → Linked for development → OpenIDEA Wiki**，确认 Scope 为 Global。若显示 Needs permission，请检查插件来源，并在信任本地构建的情况下点 **Review Permissions… → Allow**。

开发脚本在 `~/Library/Application Support/ai.l0ng.openidea/plugins` 下创建指向 `dist/openidea-wiki` 的软链接 `.linked/local.openidea-wiki`，并在 `links.json` 注册它。可用 `OPENIDEA_PLUGINS_DIR` 指定其他插件目录。脚本会移除练习项目中指向同一构建的旧软链接，保留其他插件和授权配置。若要停用全局开发版，在插件详情里禁用它。

在 IDE 中重新打开 `python.md`。如果文件已在源码标签页打开，可以用 **Open With → Wiki 文档**。将 `module.py` 放在另一个分栏即可对照阅读。正文改动同步到 OpenIDEA 的共享文档，**⌘S / Ctrl+S** 由 IDE 保存当前文件，未保存标记与关闭提醒也由 IDE 管理。

安装包是本地构建的未签名插件，ID 为 `local.openidea-wiki`。声明类型为 `customEditors`，默认匹配 `*.md` 和 `*.markdown`。可选权限为 `project.read`（项目图片和文件跳转）及 `net:ask`（HTTPS 图片按域名授权）。图片经 Rust 桥读取，保存 PNG 使用宿主对话框，不申请项目写权限。安装版和全局开发版使用同一个 ID，建议每次只启用其中一个。

## 编辑

- 输入 `/` 打开命令菜单。支持中英文筛选，例如 `/h2`、`/代码` 和 `/待办`。↑ ↓ 选择，Enter 或 Tab 确认，Esc 关闭。代码块、行内代码和链接内不会自动弹出。
- 选中文字后可加粗、斜体、下划线、删除线、标记颜色、转成行内代码或插入链接。高亮旁的小箭头可以选择文字和背景颜色。选区工具栏的「转换」可切换正文、标题、列表等，左中右对齐用于顶层正文和标题。
- 在顶层输入 `/column` 或 `/callout` 插入两栏或提示块。窄屏两栏上下排列，⌘Enter / Ctrl+Enter 可在块下继续编辑。
- 在行首输入 `# ` 至 `###### `、`- `、`1. ` 或 `> `。一至三级标题开头输入数字、英文句点和空格（如 `1. `），编号自动显示为蓝色，保留标题字重。
- 用 `/code`、选区转换或输入三个反引号后按回车或空格新建代码块，默认语言为 Python。反引号后可指定语言，已有 Markdown 中未标语言的代码块仍为纯文本。点击代码块右上角的语言名称，可搜索、用方向键选择并按回车确认，Esc 取消。语言设置只控制高亮，不执行代码。
- 代码块里按 Tab 插入四个空格，⌘Enter / Ctrl+Enter 保留缩进换行，Shift+Enter 返回正文。
- 点击 **Code block** 标题栏或左侧的 **{}** 手柄打开整块菜单。点击代码仍可直接编辑。方向键选择操作，Esc 关闭。可转换为正文、H1–H3、列表或待办，也可将代码块放入引用或提示块中。转换为文字会移除代码围栏和语言标记，无法完整保存时会取消操作。
- 顶层代码块可拖动手柄排序、上移、下移或调整三级显示缩进。缩进用独立的 Markdown 注释保存，不改动代码里的空格。其他渲染器通常只显示普通代码块。
- 右上角的复制按钮复制源码，整块菜单里的复制和剪切包含 Markdown 围栏。若宿主不允许写剪贴板，原块保留，可手动复制弹窗中的 Markdown。菜单还可创建副本、删除和在下方插入正文。只读模式仅提供整块复制。
- 输入 `**粗体**`、`~~删除线~~`、`==重点==` 或用单个反引号包住行内代码。退格可撤销刚发生的自动转换。
- 在空白段落粘贴含标题、列表、引用、围栏或表格的 Markdown，会转换成文档块。粘贴到代码块会保留原文。
- 点击待办复选框即可保存为 `- [x]`。表格内按 Tab 或 Shift+Tab 切换单元格，最后一格按 Tab 追加一行。
- `/image` 和直接粘贴的图片仍内嵌。支持 2 MiB 以内的 PNG、JPEG、GIF、WebP。项目内相对图片从当前笔记目录解析。已授权的 HTTPS 域名在打开文档时自动请求，可能向图片站点发送含查询参数的原图地址。首次授权可点击图片上的「请求授权」，再点 IDE 通知的「请求加载」，按宿主提示操作。也可运行「OpenWiki：加载网络图片」并选择图片。拒绝或失败时保留引用，点击可重试。离线预览不读盘或联网取图。
- 选中已显示的图片后拖动右下角缩放。写入带宽度的 HTML 图片标签，仍能读取原有宽度注释。
- `/screenshot` 选择 PNG 后，优先复用笔记同目录中同名且字节一致的文件，否则由宿主询问保存位置。粘贴的内嵌 PNG 可选中后点「另存 PNG」，免去重新选择源文件。建议名从 `YYYY-MM-DD-screenshot-01.png` 递增。前后端构建不一致、缺少项目读取权限或无法查重时不打开另存框，保留内嵌图片并提示原因。项目内路径含 `.scratch` 等隐藏段的笔记不读取同级文件、不查重、不另存，仅内嵌用户明确选择的 PNG。选在项目内并核对字节成功后插入相对引用，无法验证时提示并内嵌。撤销只影响笔记，不删除已保存的 PNG。
- 目录根据文件名和标题生成。点击标题跳转，编辑标题后目录同步更新。小于 900 px 的分屏默认收起目录。明暗主题跟随 IDE。

| 快捷键 | 操作 |
| --- | --- |
| ⌘ / Ctrl + B、I、U | 粗体、斜体、下划线 |
| ⌘ / Ctrl + K | 添加或修改链接 |
| ⌘ / Ctrl + Shift + H、X | 高亮、删除线 |
| ⌘ / Ctrl + Z、Shift + ⌘ / Ctrl + Z | 撤销、重做 |
| ⌘ / Ctrl + Alt + 0 至 4 | 正文或一至四级标题 |

## 文件和兼容性

表格工具栏可切换首行表头、增删行列及删除表格。拖选矩形区域后点「合并单元格」，内容按行保留。拆分后内容归左上格，撤销合并可恢复原分布。拖动单元格右缘调整列宽，「重置列宽」恢复自动宽度。合并范围、列宽、无表头状态、分栏、提示块和对齐以 OpenWiki 注释标记，其他渲染器可能忽略布局，将首行作为表头。禁用 HTML 的渲染器可能无法显示已缩放图片。

未编辑的文档保持原文。插件按顶层内容块保留源码，修改某一块时会按 Markdown 规则重新编码该块，列表、空行、转义和围栏写法可能变化。行内高亮和下划线写成 `<mark>`、`<u>`，彩色高亮沿用旧 Wiki 的限定颜色。支持读取 `[[目标|别名]]` 并保留目标。无选区时单击 HTTP(S) 链接在浏览器中打开，Option/Alt+单击可编辑；单击项目内相对文件链接请求宿主打开文件。未接入自动摘录源码、云端协作和附件上传。

普通 HTML 和 YAML 文件头以可编辑的源码显示。编辑器不会执行文档中的脚本。复杂 HTML、扩展语法及特殊表格建议使用 IDE 的文本编辑器检查源码。外部修改到达且本地还有待同步的草稿时，插件会暂停写入。请先点 **另存草稿**，再决定是否重新读取最新版本。

## 本地开发

需要 Node.js 22.19 以上、npm、`zip`、`unzip`，以及含 `wasm32-wasip2` 目标的 Rust 工具链（已用 Rust 1.100.1 验证）。开发启动脚本默认使用 `/Applications/OpenIDEA.app`，可通过 `OPENIDEA_BIN` 指定可执行文件。项目使用 OpenIDEA 0.1.42 的 SDK 和浏览器测试夹具，清单声明 `^1.5`。OpenIDEA 0.1.61 的 API 为 1.24，桌面验证范围见 [对比报告](FEISHU_COMPARISON.md)。

```sh
npm run check:lockfile
npm ci
npm run build
npm run dev
```

改动后再次执行 `npm run build`，在插件详情中点 **Reload**。修改开发版前请先保存当前笔记。重开笔记后点大纲上方的「插件诊断」，核对前端、WASM 与构建输出中的 `OpenWiki build` 标识，并查看当前文档的项目读取状态。开发链接指向磁盘目录，不能据此判定进程已经重载。只创建练习项目、不修改全局配置可运行 `node scripts/dev.mjs --prepare`。

```sh
npm run typecheck
cargo test --locked --manifest-path backend/Cargo.toml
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

Rust 桥依赖许可随包放在 `RUST_THIRD_PARTY_NOTICES.txt`，OpenIDEA SDK 的许可证为 `OPENIDEA_SDK_LICENSE`。
飞书对比的已测范围和剩余差异见 [FEISHU_COMPARISON.md](FEISHU_COMPARISON.md)。
