# 开发说明

## 结构

```
Markdown 文字 ──▶ 解析（保留每个标记的源码位置）──▶ 排版（段落缓存、块缓存）──▶ 扁平的绘制命令
                        ▲                                                         │
        按键、输入法、鼠标 ─┘ 编辑命令都在核心里                各平台外壳原样画出来 ◀─┘
```

- **Rust 核心 `crates/mdcore`**：解析、排版、编辑逻辑、生成绘制命令，平台无关。在 crates.io 上叫 `markdown-engine-native`（`mdcore` 已被别人占用），库名仍是 `mdcore`（`use mdcore::…`，编出 `libmdcore.a`、`mdcore.wasm`）；cargo 命令写 `-p markdown-engine-native`。发布：`cargo publish -p markdown-engine-native`（`tests/` 不进包，它们要读仓库里的场景和样张）。
  文字排版用 [parley](https://github.com/linebender/parley)（字体查找 fontique，整形 harfrust），公式用 [RaTeX](https://github.com/erweixin/RaTeX)。
- **C 接口**：`crates/mdcore/include/mdcore.h`（手写，和 `ffi.rs` 保持一致）。文字位置一律用 UTF-16，和各平台的文本接口一致。
- **平台外壳**：只负责把绘制命令画出来（字形、矩形、路径、图片）、转发按键和输入法、读图片。macOS（Swift + Core Text，`apple/`、`demo/macos`）、安卓（Kotlin + `Canvas.drawGlyphs`，`android/`；JNI 在 `crates/mdcore/src/jni.rs`）和网页（JavaScript + canvas，`web/`；核心编成 WebAssembly，导出的就是同一套 C 接口）。
- **图片**：核心不读文件、不解码，只把遇到的图片地址交给外壳，外壳读出原始大小告诉核心，再按编号画图（`md_image_*`、`MD_CMD_IMAGE`）。
- **自定义块**：外壳注册围栏语言（```anim 等），核心留出矩形、问外壳要高度，外壳在那里放自己的视图（`md_custom_*`、`MD_CMD_CUSTOM`；macOS 的写法见 `demo/macos/Sources/CustomBlocks.swift`）。
- **链接、目录**：核心只回答「点到的是什么链接」（`md_link_at`）和「有哪些标题、在哪」（`md_outline`、`md_find_heading`、`md_y_of`），打开、跳转由外壳决定。
- **`[[…]]` 解析**：核心把遇到的目标交给外壳，外壳回答在不在、显示什么、悬停提示（`md_wiki_*`）。
- **外观**：页边和栏宽（`md_set_page`）、主题覆盖（`md_theme_set_*`）、只读模式（`md_set_editable(false, …)`）。
- **不需要引擎的工具函数**：公式检查 `md_math_check`、转 HTML `md_to_html`。
- **多个引擎**：系统字体整个进程只扫描一次；不在屏幕上的引擎可以 `md_purge_caches` 释放排版缓存（约 240 KiB → 21 KiB）。
- **编辑方式**：光标所在的结构显示标记（「露出」），其余隐藏；Markdown 文字是唯一的真实数据，显示只是它的一种样子。按住鼠标选文字时不改露出（按下前露出的地方保持不变，字不会在指针底下挪动），松开后再按光标露出，和 Obsidian 一样（`md_hold_reveal`：外壳在 `md_mouse` 按下之前打开、松开时关掉；改了正文自动结束；macOS 编辑区、网页、安卓拖把手时都已接上）。

设计的来龙去脉见 [docs/RESEARCH.md](docs/RESEARCH.md)，各阶段的实测结果见 [docs/DEMO-RESULTS.md](docs/DEMO-RESULTS.md)。

## 目录

| 路径 | 内容 |
|---|---|
| `crates/mdcore/src` | `parse.rs` 解析、`layout.rs` 排版与缓存、`edit.rs` 编辑命令、`math.rs` 接 RaTeX、`image.rs` 图片、`custom.rs` 自定义块、`links.rs` 链接、`wiki.rs` `[[…]]` 解析、`outline.rs` 目录、`highlight.rs` 代码着色、`html.rs` 转 HTML、`theme.rs` 主题、`paint.rs` 绘制命令、`ffi.rs` C 接口、`testkit.rs` 编辑场景测试 |
| `crates/mdcore/src/bin/mdbench.rs` | 不开界面的计时程序 |
| `Package.swift`、`apple/Sources/MarkdownEngineNative` | Swift 包：视图和 Rust 核心的 Swift 包装 |
| `demo/macos` | macOS 演示 App（xcodegen 生成工程，用上面的 Swift 包） |
| `demo/ios` | iOS / iPadOS 演示 App，也是 iOS 版的自测入口（`Sources/SelfTest.swift`、`EditorTest.swift`）；`UITests` 是真机触摸测试 |
| `demo/shared` | macOS 和 iOS 演示 App 共用的编辑场景读取 |
| `android/markdown-engine` | 安卓库 `tech.xvanturing.markdownengine`：`MarkdownView`（编辑视图，自己滚动）、`MarkdownStaticView`（列表里的只读视图，按内容定高）、`MdEngine`（引擎包装）、`MdPainter`（画绘制命令）、`MdInputConnection`（输入法） |
| `android/demo` | 安卓演示 App，也是安卓上的测试入口（用 adb 启动测试模式） |
| `web/` | 网页库（ES 模块，不用打包工具也能用）：`src/core.js` 加载 WASM、包装 C 接口，`src/fonts.js` 字体，`src/painter.js` 在 canvas 上画绘制命令，`src/view.js` 编辑视图；`index.d.ts` 类型；`demo/` 演示页；`test/` 浏览器测试 |
| `samples/` | 样张 `demo.md` 和它用到的图片；README 预览图用的 `showcase.en.md` / `showcase.zh.md` |
| `tests/editing/*.cases` | 编辑场景测试 |
| `scripts/` | `fetch-deps.sh` 下载依赖、`build-macos.sh` 编译、`test.sh` 跑全部测试、`build-xcframework.sh [--ios]` 编 Swift 包要用的 xcframework、`test-ios.sh` iOS 版的编译和自测、`build-android.sh` / `test-android.sh` 安卓的编译和测试、`build-web.sh` / `test-web.sh` / `fetch-web-fonts.sh` 网页的编译、测试和随包字体 |
| `docs/` | 调研报告、实测结果、测试说明、README 里的预览图（README.md 是英文版，默认显示；中文版是 README.zh-CN.md） |

## 在 App 里使用（Swift 包）

仓库根目录的 `Package.swift` 提供 `MarkdownEngineNative` 模块（macOS 是 AppKit 视图，iOS / iPadOS 是 UIKit 视图，见下面「iOS / iPadOS」；Rust 核心的 Swift 包装两边共用），C 接口在 `CMarkdownEngineNative` 模块。

1. 检出一个发布 tag 到一个不改动的目录，在里面运行一次 `scripts/build-xcframework.sh`。
   它离线编出 `apple/CMarkdownEngineNative.xcframework`（arm64 + x86_64）；没有改动时不重编、不重新打包。
   Xcode 解析包时这个 xcframework 必须已经存在，所以要在 xcodebuild 之前运行，不能放在编译阶段的脚本里。
2. 把这个目录作为本地 Swift 包加进工程（xcodegen：`packages: MarkdownEngineNative: path: …`），依赖 `MarkdownEngineNative`。
3. 部署目标 macOS 14+。

| 类型 | 用途 |
|---|---|
| `MarkdownEditorView` | 可编辑视图，`makeScrollView()` 放进滚动视图 |
| `MarkdownStaticView` | 只读视图，`height(forWidth:)` 同步返回高度，对话列表里一条一个 |
| `MDEngine` | 引擎包装：页边 `setPage`、主题 `setThemeColor` / `setHeadingScales` / `setHeadingGaps` / `setThemeValue`、目录、表格、查找等；`raw` 可直接调 C 接口 |
| `MDImageLoader` | 读图片（SVG 交给系统的 `NSImage`，按矢量画；系统读不了时显示占位）；`resolve` 交给宿主找文件；动图（GIF、动态 PNG / WebP / HEIC）在屏幕上时按每帧的时长播放，`animates` 默认跟随系统的「减弱动态效果」，`viewerImage(_:)` 给查看器用的原图；`reload(_:)` 只让给出的几张重新取（图片后到、换了），其他的不动，之后调视图的 `refresh()` |
| `MDVault` | 笔记库里按文件名找文件：`find("cat.png", near: 文档所在文件夹)`；写了部分路径（`img/cat.png`）的按路径结尾匹配；重名时文档所在文件夹优先，其次路径最短；跳过隐藏文件夹（`.obsidian`、`.git`）；第一次查找时读一遍库，文件变了调 `reload()`。`MDImageLoader.vault` 设上后，文档旁边找不到的图片就到库里找 |
| `engine.wikiEmbedsAreImages` | 每个 `![[…]]` 都当图片，不看扩展名（默认关；C 接口 `md_set_wiki_images`，安卓 `setWikiImages`），给 `![[…]]` 一律是图片、而且除了名称还带别的信息的宿主（Perch 的 `![[名称|UUID]]`）：最后一段是尺寸（`300`、`300x200`）时作为尺寸，其余的整段（`名称|UUID`）作为图片地址交给 `resolve`，同名不同 UUID 是两张图；占位文字用名称。要在设文字之前设（改了会重新解析） |
| `MDImageViewer` | 内置的大图查看器：单独的窗口，适应屏幕，双指或 ⌘+ / ⌘− / ⌘0 缩放，Esc 关闭；`windows` 是打开着的窗口 |
| `MDCustomBlocks` + `MDCustomBlockProvider` | 自定义块：宿主报高度、给可交互视图（编辑视图里盖上去）、给静态图（只读视图里画）；视图经 `MDCustomBlockContext` 写回源码、把光标放进源码、`remeasure()` 请引擎重新问高度（源码不变，比如折叠；视图保留，只改位置和大小；C 接口 `md_custom_remeasure`，只读视图里不起作用） |
| `MDStrings.localize` | 视图里的文字（右键菜单）；默认按 App 的语言选中文或英文，宿主可换成自己的本地化 |

可编辑视图的宿主接口：`setText`（不算用户改动）、`onTextChange`（给出新全文）、`select(_:scrollToVisible:)`、`replace(_:with:)`（一步撤销）、
`selectedRange()` / `selectedText`（原文）/ `engine.selectedShownText`（显示出来的，⌘E 用它查找）、`rects(for:)` / `screenRect(for:)`、`scrollTo(position:)`、`keyInterceptor`（按键先给宿主）、
`menuCustomizer(menu, context)`（右键菜单再加工；`context` 带点中的位置、是否点在字上、点中的链接）、`onLinkClick`（⌘ 点链接）、`resolveWiki` + `reloadWiki()`、`resolveEmbed` + `reloadEmbeds()`（设了才展开单独一行的 `![[笔记]]`：返回那篇笔记的 Markdown，`#标题` 的那一节由引擎挑出来；`.pdf` 等文件不展开）、`onAppearanceChange`（深浅色变了，宿主重设颜色后 `refresh()`）、
`placeholder`、`spellCheck`、`formatsListIndentation`（`setText` 时把第一项就用 Tab 缩进 4 列以上的列表改成标准缩进，作为一次可撤销的修改，经 `onTextChange` 交给宿主保存；默认关；`formatListIndentation()` 随时调用）、`cjkLatinSpacing`（汉字和英文字母、数字挨着时显示时隔开四分之一个字宽，像 Word 那样；默认关，文字不变；只读视图也有）、`onFind`、`onSelectionChange`、属性面板（`propertiesCollapsed`、`onPropertiesCollapsedChange`、`showsEmptyPropertiesBar`、`engine.addProperty()`）、
按标题折叠（`onFoldChange` 给出折叠的标题；要记住就存起来，下次 `setText` 之后设回 `engine.folds`；`engine.foldAll(_:)`、`engine.foldAtCaret(_:)`、`engine.unfold(at:)`）。
折叠的三角画在左页边里，页边太窄（小于字号的 1.2 倍）时不画；`setText` 会清空折叠。

**系统查找栏**：`usesFindBar = true`（默认关）后，⌘F / ⌥⌘F / ⌘G / ⇧⌘G / ⌘E 和「编辑 ▸ 查找」菜单（`performFindPanelAction:` / `performTextFinderAction:`，菜单项按 `NSTextFinder` 校验）都交给系统查找栏（`NSTextFinder`，和文本编辑、备忘录同一条：搜索框、个数、上一个 / 下一个、完成、替换），放在 `makeScrollView()` 的滚动视图里文字上面；不再调 `onFind`。编辑区自己是 `NSTextFinderClient`，按原文（Markdown 源码）找，位置和 `replace` 一致；边输边找打开。查找栏走到一个命中时引擎把它选中（`engine.selectRevealing`，C 接口 `md_select_revealing`）：折叠的标题段落打开，收成图标的链接地址里的命中把那个地址临时显示成文字（选区一移开就收回），标记照常在光标处露出。替换照原文，一次替换一步撤销，「全部替换」也只算一步。查找标记（系统画的浅黄底）里的字由编辑区自己画（`drawCharacters(in:forContentView:)`）：只画显示出来的字、公式、图片，统一用近黑色，不画底色和下划线，浅色、深色模式一样。
**普通链接**（两个视图都有）：`resolveLink`（排版时对每个 `[文字](地址)`、`<地址>` 问一次，参数是地址原文；光秃的网址不问）返回 `MDLinkInfo`：`exists`（false 画成灰色）、`tooltip`（悬停提示）、`symbolName` + `symbolColor`（在链接文字前面画一个 SF Symbol，颜色不给时用链接色），返回 nil 按普通链接画；宿主那边的状态变了调 `reloadLinks()`。C 接口 `md_set_link_info`、`md_link_info_*`，图标是绘制命令 `MD_CMD_ICON`（`font` 是地址编号，宿主画自己的图标）。
**地址收成图标**（只有可编辑视图）：`collapseLinkURLs`（默认关）打开后，光标进到 `[文字](地址 "标题")` 里时文字和方括号照常露出，`(地址 "标题")` 整段画成一个链接图标：左右移动把它当一个字跳过，图标后退格（图标前按 Delete）第一次选中整段地址、第二次才删，鼠标悬停显示完整地址（百分号解码），拷贝、剪切、查找替换、撤销都照原文。表格里的链接也收；`[文字][标签]`、`<地址>`、光秃的网址、图片不收。点图标调 `onLinkURLClick(MDLinkURLClick)`：`range` 是整段 `(…)`，`urlRange` 是地址本身（不含尖括号和标题），`url` 是地址原文，`rect` 是图标在视图里的位置（放 `NSPopover` 用）；点之前光标已经放到图标后面，宿主用 `replace(urlRange, with:)` 写回后光标还在图标后面、地址还是图标；返回 false 按普通点击放光标。C 接口 `md_set_collapse_link_urls`、`md_link_url_at`。

**不换行的列**（本引擎自己的写法，一直生效，Joplin 模式不认）：表格分隔行里用 `=` 代替 `-`——`:==`、`:=:`、`==:`、`===`，对齐方式照旧由冒号决定——这一列的格子保持一行，不换行，表格放不下时整张横向滚动（和别的宽表格一样）。注意：GitHub、Obsidian、Typora 只认 `:?-+:?`，在那些软件里这张表会显示成普通文字。表格操作（加列、删列、移列、改对齐）保留这一列的 `=`；导出 HTML 时这一列的格子带 `white-space:nowrap`。竖屏手机上变成卡片的表格不受影响。所有列都写成 `=`（分隔行里没有 `-`）也是表格。切换：`table_op` 的 `MD_TABLE_TOGGLE_NOWRAP`（18）只把分隔行里光标所在列（合并的格子按它的第一列）的 `-` 和 `=` 互换，冒号、空格、别的列和格子内容都不动，一步撤销、选区不变；`md_table_nowrap`（Swift `tableNowrap`、安卓 `MdEngine.tableNowrap`）读这一列现在是不是 `=`，表格外和 Joplin 模式是 nil。macOS 编辑区表格右键菜单在「对齐列」下面有一项「本列不换行」（键 `Don't Wrap Column`），带勾。安卓视图没有表格菜单，只有引擎接口。

**遮住的内容**（用来学习，`hide.rs`，各平台都有）：`hideContent`（Swift 两个视图、安卓 `MarkdownView` / `MarkdownStaticView`；网页 `MdEngine.setHide`；C `md_set_hide`），默认关，打开时重新解析。行内 `||答案||`（Discord 的写法；中间的文字不能以空白开头或结尾，所以 `a || b || c` 还是文字；表格格子里 `|` 是分隔符，写成 `\|\|答案\|\|`——在格子里直接打 `||答案||` 存下来就是这样，别的软件打开表格也不会坏；格子里退格 / Delete 把 `\|` 当一个字删）遮住时显示成一个带底色的小眼睛，整段当一个字；整块用提示框 `> [!hide] 标题`，遮住时只显示标题行（标题前一个小眼睛，没写标题时显示「…」），内容像折叠的标题段落一样收起来，光标跳过。点眼睛显示内容，显示后眼睛带一道斜线，再点又遮住。只改显示、不改正文：状态按位置记、随编辑移动，打开笔记时全部遮住；`showAllHidden(true / false)`（C `md_set_hide_all`）全部显示 / 全部遮住并清掉点过的。编辑时光标挨着 `||…||` 和别的标记一样露出原文；查找、撤销把选区移到遮住的内容里时自动显示。点眼睛和 `<details>` 的 ▸ 一样算一次折叠变化（`foldRevision` 加一，安卓点眼睛不弹键盘）。开关关着时 `||…||` 是普通文字，`[!hide]` 是普通提示框；Joplin 模式不认。导出 HTML 是 `<span class="spoiler">`。
右键菜单「遮住 / 取消遮住」（只在开关开着、可编辑时有）：选中一段文字时 macOS 编辑区右键菜单和安卓选区菜单里有「遮住」，把选区（不含首尾空白）包成 `||…||`，表格格子里写 `\|\|…\|\|`，光标放在后面；选区或光标在遮住的文字里（含挨着它的两头）时是「取消遮住」，只去掉两头的分隔符、选中原来遮住的文字。都是一步撤销。选区跨行、跨段、跨格子，在代码块、公式块里，切开了行内代码、公式、链接地址、图片、HTML 标签或 `**` 这类标记，或者里面已经有遮住的文字、有 `||` 时不显示「遮住」。macOS 右键点在小眼睛上不会显示答案，光标放到它后面（`md_context_press`，编辑区右键改用它）。接口：C `md_spoiler_action`（`MD_SPOILER_HIDE` / `MD_SPOILER_UNHIDE` / 0）、`md_toggle_spoiler`、`md_context_press`；Swift `spoilerAction`、`toggleSpoiler()`、`contextPress(_:)`，编辑区动作 `toggleSpoiler(_:)`；安卓 `MdEngine.spoilerAction` / `toggleSpoiler()`，`MarkdownView.contextAction(MarkdownView.SPOILER_ITEM)`。菜单文字：Swift `Hide` / `Unhide`（遮住 / 取消遮住），安卓 `md_hide` / `md_unhide`。

**长公式收起**（可编辑视图，`longmath.rs`）：`collapseLongMath`（默认关）打开后，TeX（不算 `$`）超过 `longMathLength`（默认 40，0 表示所有公式）个字符的行内公式 `$…$` 和块公式 `$$…$$`，光标进去也照样画成公式、不展开源码——表格格子里的长公式编辑时不再把表格撑开（光标在它前后时表格大小完全不变）。短公式照旧。光标把它当一个字跳过；←/→ 走到它旁边时先整个选中它（再按一次离开），公式后退格 / 公式前按 Delete 第一次选中、第二次才删，选中时打字替换掉它；选中时回车引擎不改正文。点它、或者选中时按回车，调 `onMathClick(MDMathClick)`：`tex` 是 TeX（不带 `$`，块公式各行去掉 `> ` / 缩进），`range` 是整个公式，`texRange` 是分隔符中间的 TeX 原文，`isBlock`，`rect` 是公式在视图里的位置（放 `NSPopover` 用）；点之前光标已经放到公式后面；返回 false 按普通点击放光标。写回用 `replaceMath(click, tex:)`：一步撤销，光标在公式后面，引用块、列表里的块公式每行补回前缀，一行的 `$$ … $$` 改完仍是一行（TeX 也是一行时）。查找走到收起的公式里时临时展开源码，选区一移开就收回。块公式收起后排成一行里只有一个公式，比版心宽时横向滚动。写错的公式收起时显示红色的源码（整段一个字）。弹出框里预览：`MarkdownStaticView` 显示 `"$" + tex + "$"`（块公式用 `$$`）即可，每次改文字只解析排版这一个公式，开销很小；出错信息用 `MDEngine.mathError(tex, display:)`。C 接口 `md_set_collapse_long_math`、`md_math_at`、`md_selected_math`、`md_replace_math`；安卓 `MarkdownView.collapseLongMath` / `longMathLength` / `onMathClick(MdMathClick)` / `replaceMath(click, tex)`（软键盘、硬件键盘的回车都会调）；网页 `MdEngine.setCollapseLongMath(on, len)` / `mathAt` / `selectedMath` / `replaceMath`（视图层还没有点击回调）。

合并单元格（写法同 Obsidian 插件 Sheets Extended）：只写 `<` 的格子并入左边，只写 `^` 的并入上面；合并区域必须是矩形，表头不和正文合并，对不上的 `<` / `^` 照原样显示，`\<` 显示成 `<`。规则在 `parse::table_spans`，排版、转 HTML（`colspan` / `rowspan`）、读屏、查找都按它。光标在被合并的格子里时这一格照原样显示（刚打下的 `<` 看得见，可以删）；Tab、回车跳过被合并的格子。表格操作 `MD_TABLE_MERGE_RIGHT` / `MERGE_DOWN` / `UNMERGE`（合并时被并进来的文字接在后面，中间用 `<br>`），`md_table_span`（Swift `engine.tableSpan`）给出光标所在格子占几列几行；在合并区域里插入行列，区域跟着变大，跨行 / 跨列的格子所在的行 / 列不能移动。从网页粘贴的表格，`colspan` / `rowspan` 转成 `<` / `^`。
比页面宽的表格横向滚动，两个视图自己处理：横向的触控板 / 鼠标滚动（`scrollWheel` 里交给 `engine.scrollTable(with:in:)`，竖向的照常交给外面的滚动视图）、拖动表格下面的滚动条、光标移进看不见的格子时自动滚过去。
自己画的宿主要处理两条新的绘制命令：`MD_CMD_CLIP`（保存绘制状态并裁剪到矩形）和 `MD_CMD_UNCLIP`（恢复），`MDPainter` 已经处理。滚动位置按表格在文中的位置记住，跟着编辑移动；`setText` 换了前面的文字时清掉（流式输出只在后面追加，不受影响）。

粘贴和拖入（`paste(from:plain:)`，⌘V、拖放、「服务」都走它）：本视图复制的内容按 Markdown 原文；图片交给 `onPasteImage`（截图、浏览器里复制的图片给 `data`，Finder 里的图片文件给 `fileURL`），宿主存好后返回要写进 `![](…)` 的路径（要自己决定写法时用 `onPasteImageMarkdown`，返回值原样插入，比如 `![[文件名]]`；两个都设时用它），不设就不粘贴图片；
其他 App 的 HTML 转成 Markdown；其余是纯文字。光标在代码块、公式、属性、表格里，或用 ⌥⇧⌘V（`pasteAsPlainText`）时总是纯文字。演示 App 把图片存进文档旁边的 `assets/`。

可编辑视图在 `engine.setEditable(false)` 时按只读处理：不画光标、不启输入法，菜单只有拷贝和全选，⌘X / ⌘V / 撤销不响应，普通点击就打开链接。

只读视图：`markdown`、`height(forWidth:)`、`onHeightChange`（网络图片到了）、`onLinkClick`（普通点击）、`menuCustomizer`、`resolveWiki`、`resolveLink` + `reloadLinks()`、
`setHighlights`（文字底下的底色）、`clearSelection()`、`purgeCaches()`（滚出屏幕时）、`drawsBackground`、`onAppearanceChange`、
`acceptsMouse`（关掉后不接鼠标、不设指针，外面的卡片接管点击和拖动）。页边默认 0。`MDCustomBlockProvider` 和 `MDCustomBlocks` 在主线程上（`@MainActor`）。

点图片（只读时单击，编辑时 ⌘ 点击）交给 `onImageClick`（`MDImageClick`：图片编号、写的地址、在视图里的位置），返回 false 或不设时用 `MDImageViewer` 打开 `images.viewerImage(_:)` 的原图。`engine.image(at:)`（C 接口 `md_image_at`）给出某点上的图片。
嵌入的笔记和整段 HTML 里的文字可以选中复制：在里面按下拖动、双击（一个词）、三击（一段），选的是那段文字（「旁选区」，引擎 aside.rs），`selectedText` 给出选中的 Markdown，选中时不画光标，「拷贝」可用（`engine.hasSelection`）；在别处按下、打字或文档一变就取消。不能从正文一直选进框里。C 接口：`md_aside_selection`（有没有、第一块的位置）、`md_aside_active`（这次按下在框里，视图不要滚到光标）。嵌入框里点笔记名打开那篇笔记，点内容是选字。
编辑视图支持滚动视图的 `contentInsets`（正文滚到透明工具栏底下：关掉 `automaticallyAdjustsContentInsets`，`contentInsets.top` 设成工具栏高度）：打开文档、`scrollTo(position:)`、选中和光标跟随、翻页、拖选到顶部都按扣掉内边距后露出来的部分算，短笔记不会多出一段可滚的距离。
`onDrawBackground`（两个视图都有）：在页面底色之上、文字之下画背景图案（纸纹、方格、点阵），传入当时的 context 和要画的矩形，坐标是视图自己的（翻转的，原点在文档左上角），图案跟着文字滚；代码块、表格、引用框自己的底色照样盖在上面。
嵌入的笔记（`![[笔记]]`）和整段 HTML 里的链接也会交给 `onLinkClick`（`engine.link(at:)` 先查这些链接，再查嵌入框本身）；嵌入笔记里的相对链接是相对那篇笔记的，宿主自己换算。
`<details>`：默认收起（写了 `open` 的展开），点摘要行前的三角（只读时整行）展开 / 收起，状态不归宿主管，每次打开文档都从原文开始；收起的内容光标会跳过，查找、撤销把选区移进去时自动展开。
可折叠提示框（Obsidian 写法，`callout.rs`，一直生效，各平台都有）：`> [!note]- 标题` 默认收起，`> [!note]+ 标题` 默认展开，不带 `+` / `-` 的不能折叠、不画三角。标题后面画 ▸ / ▾（从右往左的提示框收起时是 ◂），点它展开 / 收起，只读时整个标题行都能点；光标在标题行上露出原文时不画三角（`+` / `-` 看得见）。和 `<details>` 一样：只改显示不改正文，状态按位置记、随编辑移动，每次打开文档按 `+` / `-` 重新开始；收起的内容光标跳过，查找、撤销把选区移进去时自动展开；点三角算一次折叠变化（`foldRevision` 加一）。「全部折叠 / 全部展开」（`foldAll`，C `md_fold_all`）连同标题一起折叠 / 展开它们，`anyFolded`（C `md_any_folded`）告诉有没有收起的标题或提示框；macOS 编辑区右键菜单改成「全部折叠 / 全部展开」（键 `Fold All` / `Unfold All`，原来是 `Fold All Headings` / `Unfold All Headings`）。安卓 `MdTextBlock.tap`（C `md_hide_tap`）也能点三角。遮住内容开着时 `[!hide]-` / `[!hide]+` 照遮住的规则（小眼睛、默认遮住），关着时是普通的可折叠提示框。嵌入的笔记、整段 HTML 里的提示框不折叠；Joplin 模式不认提示框。
脚注按第一次被引用的顺序显示成 1、2、3…（定义处也一样，不挪位置），没被引用的显示原来的名字；读屏正文、查找按显示的数字。

脚注由两个视图自己处理，不经过 `onLinkClick`：点引用（编辑视图里 ⌘ 点击）滚到定义，点定义开头的编号滚回第一处引用，鼠标停在引用上显示脚注内容。
要自己处理时用 `engine.footnote(at:)`。`#标签` 的点击交给 `onTagClick`（编辑视图 ⌘ 点击，只读时普通点击；不设就不能点），`engine.tags` 是文档的全部标签（属性里的 `tags` 在前）。`MDEngine.markdown(fromHTML:)` 把剪贴板里的 HTML（网页、Word、Pages、Google 文档）转成 Markdown；代码编辑器复制的内容返回 nil，应按纯文字粘贴。

演示 App（`demo/macos`）就是用这个包写的，可以当例子看。

## iOS / iPadOS

同一个 Swift 包、同一个模块 `MarkdownEngineNative`，iOS 17 以上，也能编成 Mac Catalyst。只读视图 `MarkdownStaticView`（v0.52.0 起）、编辑视图 `MarkdownEditorView`（v0.53.0 起）。

```bash
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-ios-macabi   # 第一次
scripts/build-xcframework.sh --ios   # macOS + 真机 + 模拟器 + Mac Catalyst；不带 --ios 时只有 macOS
```

类型和成员名与 macOS 版一样，只有系统类型不同：`NSView` → `UIView`、`NSColor` → `UIColor`、`NSMenu` → `UIMenu`、`NSImage` → `UIImage`，自定义块 `snapshot` 的 `NSAppearance` → `UITraitCollection`。包里给了两边通用的名字 `MDView`、`MDColor`、`MDImage`、`MDAppearance`，要两端编同一份代码时用它们。区分平台用 `#if os(macOS)`：在 Catalyst 里 `canImport(AppKit)` 也是真的。

只读视图（`MarkdownStaticView(dark:baseSize:)`，设 `markdown`）：视图和正文一样高，由外面的列表或滚动视图滚动。
- 高度：`height(forWidth:)` 同步算好；用自动布局时视图有固有高度，自动行高的列表在行还没有宽度时先设 `preferredMaxLayoutWidth`；高度自己变了（网络图片到了、点开折叠的内容）调 `onHeightChange`。
- 绘制：正文按 512 点一段分块画，只画屏幕附近的几段，很长的回复不会占大量显存（自测里约 7.7 万点高的正文只有 3～4 段）。分块是图层，要把正文画成图片用 `drawContent(in:rect:)`。
- 点按：链接（`onLinkClick`，没接手的网址交给系统打开）、标签（`onTagClick`）、图片（`onImageClick`，没接手时全屏看图）、脚注（滚到定义）、遮住内容的小眼睛、折叠箭头。点普通文字不拦，交给外面的卡片或列表行；`tap(at:)` 可以由宿主自己调。`acceptsMouse = false`（名字和 macOS 一样）时不接任何触摸。
- 选字：长按、拖手柄、放大镜、菜单都是系统的（`UITextInteraction`），不弹键盘。拷贝的内容和 macOS 一样是 Markdown + HTML。`menuCustomizer` 收到系统准备好的 `UIMenu`。嵌入的笔记和 HTML 块里的文字还不能选。
- 宽表格、宽公式：横向滑动，有惯性；手指竖着滑、或者已经到头时，手势交给外面的滚动视图。`tableCards` 默认 1，窄屏上宽表格显示成卡片，和安卓一样。
- 字体：中文用系统的苹方。iOS 18 起苹方只有苹果自己的 hvgl 字形格式，核心用的字体库（fontique）不认，中文会全是方块；Swift 层（`MDSystemFonts.swift`）在第一个引擎创建前向系统要这个字体除字形以外的数据表（约 0.7 MB），登记给核心排版，画字仍用系统的苹方。macOS 上只有老格式苹方（按需下载的那份）不在时才会走这条路。
- 图片：`MDImageLoader` 用法同 macOS。UIKit 没有公开的 SVG 解码，要显示 SVG 就给 `decodeSVG`，不给时显示占位框。
- 旁白（VoiceOver）整篇读显示出来的文字。

编辑视图（`MarkdownEditorView(engine:)`，放在 `makeScrollView()` 返回的滚动视图里，和 macOS 一样）：`setText` / `text`、`onTextChange`、`select`、`replace`、`scrollTo(position:)`、`engineDidChange()`、`onFoldChange`、`onPasteImage`、`collapseLinkURLs`、`collapseLongMath`、属性栏、占位文字等成员名同 macOS。
- 光标、手柄、放大镜、菜单、键盘和输入法都是系统的（`UITextInput` + `UITextInteraction`），打字规则全部走引擎：回车续列表、括号自动补全、表格里 Tab / 回车等和别的平台一致。
- 点按：点画出来的链接、标签直接打开；光标已经在链接里时，再点是放光标、改文字。勾选框、小眼睛、折叠箭头点了就生效，不弹键盘。点图片和脚注是把光标放过去。手指拖动时版面不变，抬起后才露出标记。
- 键盘：滚动视图自己在下面留出键盘的高度，光标不会被挡；宿主已经让视图避开键盘时不会重复留。键盘上方的工具条用 `inputAccessoryView`。弯引号和长破折号默认关（会改坏 `---`、`"标题"`），`autocorrectionType` 等键盘选项都能设。
- 硬件键盘：方向键（⌥ 按词、⌘ 到行首尾和全文首尾、⇧ 选择）、Tab / ⇧Tab、⇧回车、⌥⌫、⌘⌫、⌘Z / ⇧⌘Z、⌘⌥[ 和 ⌘⌥]。组字时方向键归输入法。`keyInterceptor` 收到的是 `MDKeyPress`（macOS 是 `NSEvent`），补全列表打开时用。
- 撤销用引擎的历史，系统的撤销方式（三指手势、摇一摇、iPad 键盘上的按钮）经 `undoManager` 走到引擎。
- 菜单：系统的剪切、拷贝、粘贴等之外，有选区能遮住时加「遮住」，光标在表格里时加「表格」（插入、删除、移动、合并、对齐），在拼错的词上时加改正建议；`menuCustomizer` 可以再改。
- 只读：`engine.setEditable(false)` 后调 `refresh()`，就只能选字、不弹键盘。
- 查找替换：`usesFindBar = true`（默认关）用系统的查找栏（`UIFindInteraction`，和备忘录里的一样），`showFindBar(replace:)` 打开，⌘F、⌥⌘F、⌘G、⇧⌘G、⌘E 也归它；关着时这些键交给 `onFind`。和 macOS 一样按 Markdown 原文找：走到一处匹配就选中它，收起的章节会展开，藏着的标记、链接地址会露出来。「全部替换」是一步撤销。选项里的忽略大小写、全字匹配都有效。
- 拼写检查：`spellCheck`（默认开；`spellCheckingType = .no` 也会关掉）。只查屏幕附近的正文，代码、公式、链接地址不查，正在打的词不标；选中或光标在红线词上时，菜单最前面是改正建议，后面有「记住拼写」「忽略拼写」。用键盘和系统设置里的语言查，中日韩除外（系统的中文检查认为英文单词都对）。系统的检查器只能在主线程上用，所以每次最多占 4 毫秒，分几次查完，结果按文字记住。
- 拖放：长按选中的文字可以拖走。在同一篇里是移动（一步撤销），拖到别的 App 是 Markdown + HTML + 纯文本；从别处拖进来和粘贴的规则一样，图片交给 `onPasteImage`。拖动时光标跟着手指，版面不变，靠近边缘会滚动。
- Apple Pencil 随手写：系统对可编辑的 `UITextInput` 视图自动生效，我们只在写的时候收起占位文字。还没有在 iPad 上试过。

接系统输入时要注意（都是真机上试出来的）：系统画的光标只在收到「选区变了」（`selectionDidChange`）时才动，组字时也要发；「文字变了」（`textDidChange`）只在结果和键盘预期的不一样时发，组字时发会打断拼音。韩文键盘先删后插，两步之间不能发任何通知。点一行右边的空白时，系统会把光标吸附到换行之后或表格的隐藏竖线上，要自己拉回点的那一行。

自己接触摸的宿主可以用核心的两个新接口：`md_set_host_selection`（选区由系统画，`md_paint` 不画）和 `md_control_at`（这一点上是不是可以点的控件）。

测试：`scripts/test-ios.sh`（见 docs/TESTING.md）。

## 安卓

需要安卓 SDK + NDK、`rustup target add aarch64-linux-android`、`cargo-ndk`、JDK；Gradle 用 `android/gradlew`（固定 9.8.0），安卓 Gradle 插件 9.4.1，`--offline` 用本机已缓存的，不联网。最低安卓 12（API 31，画字用的 `Canvas.drawGlyphs` 从这一版起才有），现在只编 arm64-v8a。

```bash
bash scripts/fetch-android-deps.sh  # 只在第三方依赖变了时跑一次（联网下载到 Gradle 缓存；现在只有 AndroidSVG）
bash scripts/build-android.sh     # Rust 核心 → jniLibs/arm64-v8a/libmdcore.so，再编出 android/demo/build/outputs/apk/debug/demo-debug.apk
bash scripts/build-android.sh --lib-only  # 只编 libmdcore.so（引用这个库的 App 用：库的 Kotlin 代码由 App 自己的 Gradle 编）
bash scripts/test-android.sh      # 没有设备时后台启动模拟器 mdengine_test；引擎测试在设备上跑一遍；App 里跑按键场景；截图
```

`test-android.sh` 做三件事：
- 引擎自己的测试（单元测试、编辑场景、随机文本、样张回放）编成安卓程序，连同 `tests/`、`samples/`、`docs/` 推到设备上，用安卓的系统字体跑（`MD_ROOT` 指向推过去的目录）。
- 演示 App 的 `cases` 模式：同一批 `tests/editing/*.cases`，命名键走按键事件（外接键盘），打字、`<Commit:…>` 走输入法接口的 `commitText`，`<Marked:…>` 走 `setComposingText`，`<Paste:…>` 走剪贴板；宽 700 dp、15 号字，和 macOS 的按键场景一样；`custom=anim:80` 注册一个固定高度的自定义块。
- 测试要在前台跑（后台的界面不排版、读不到剪贴板）：脚本启动前唤醒屏幕，测试模式保持亮屏；设备有锁屏密码时要先解锁（HyperOS 不让测试界面显示在锁屏上方）。
- `apitest` 模式：在真实视图上合成触摸（也直接调用读屏服务会用的接口），检查点按放光标、拖光标把手、长按选词、拖选区把手、横扫宽表格、输入法组字和上屏、只读时点链接、`[[…]]` 的解析（只问一次、显示文字、点击、鼠标悬停提示、重新询问）、属性面板（点标题收起并回调、设置、空栏）、剪贴板（复制带 HTML、贴回原文、网页 HTML 转 Markdown、纯文本粘贴、代码块里贴纯文本）、图片（粘贴、文字和图片同时有、输入法发图片）、拼写检查（标红、正在打的词、建议菜单、忽略；设备没有拼写检查服务时这几项跳过）；再把几个 `MarkdownStaticView` 放进 `ScrollView`（下面一个输入框），检查高度、竖着拖滚动列表、横扫表格不滚列表、点链接和标签、长按选词且输入框保住焦点。
- `chat` 模式：气泡里的回复，用来看效果（`--es mode chat`）。
- `snapshot` 模式：把编辑视图画成 PNG 拉回来（`demo/macos/build/android-snapshot.png`）。

真机：连着的设备优先于模拟器（多个时用 `ANDROID_SERIAL` 指定）。设备接在另一台 Mac 上时，把那台的 adb 服务经 ssh 转到本机的另一个端口，两边 adb 版本要一样：

```bash
ssh -N -L 5038:localhost:5037 <那台 Mac> &
ADB_SERVER_SOCKET=tcp:localhost:5038 ANDROID_SERIAL=<设备序列号> bash scripts/test-android.sh
```

演示 App 正常打开时，每次文字变化都把全文写进日志（`adb logcat -s MdDemo`，`⏎` 是换行），手动试输入法时用来核对结果。`adb shell setprop log.tag.MdPainter DEBUG` 之后，绘制时把用到的每个字体名写进日志（查缺字时看是哪个字体）。

手动启动测试模式：`adb shell am start -n tech.xvanturing.markdownengine.demo/.MainActivity --es mode snapshot --es file wide-table.md --es find 社会主义 --ef hscroll 300`，结果在 App 的 files 目录（`adb shell run-as tech.xvanturing.markdownengine.demo cat files/snapshot.txt`）。

`MarkdownStaticView`（聊天回复、气泡、习题）：`markdown` 设文字；高度等于内容的高度（`onMeasure` 按给的宽度当场排版，图片、嵌入的笔记都算在内），`heightForWidth(px)` 不经过布局直接给出高度；不自己滚动，竖向滑动交给外面的列表，只有横扫宽表格、宽公式时接手（这时不让列表拦截）；默认没有页边、背景透明（`drawsBackground`），尊重内边距（气泡的留白）；不抢焦点，聊天输入框的键盘不会收起；长按选词、拖把手、复制；`onLinkClick`、`onTagClick`。两个视图的引擎在没人调 `close()` 时，等视图被回收后自动释放（列表里的视图）。

行数上限：`maxLines`（两个视图都有；引擎的 `md_set_max_lines`，Swift 是 `MDEngine.setMaxLines`）只显示前几行，后面还有内容时最后一行末尾是「…」；段落折行后每行算一行，独占一行的公式、表格的一行、横线、图片各算一行。先整篇排完再数行（占满一行的块公式不会被当成放不下），高度到最后一行为止；最后一行是公式、表格或图片时不加「…」，直接截掉。`truncated` 表示有没有截掉。从右往左的文字不加「…」，只截掉。

`MdTextBlock`（不经过视图，画到任意 `Canvas` 上：页面上的批注气泡）：`MdTextBlock(宽度, 字号, maxLines)`，设 `markdown` 后 `height` 给出高度（点），`draw(canvas)` 从画布原点开始画，宿主自己平移、缩放、裁剪；捏合缩放只改缩放比例，不重新排版。`linkAt` / `tagAt` 按块内的点取链接、标签。公式在排版时同步排好。图片：`imageDrawable` / `images` 在排版时同步询问，还在加载的先返回 null（画成占位框），拿到后调 `reloadImages(地址)`，`onChange` 通知高度或画面变了。自定义块不画，位置在 `engine.customFrames`。遮住的内容：`hideContent`（默认关）、`showAllHidden(shown)`；`tap(x, y)` 按块内的点处理点按——点到小眼睛就显示 / 遮住、调 `onChange` 并返回 true（宿主在 `onChange` 里重新读 `height`、重量气泡、重画），没点到返回 false，宿主照常处理（C 接口 `md_hide_tap`，只管眼睛，不动选区）。

图片晚到：两个视图的 `images` / `imageDrawable` 在主线程排版时调用。大图不要在回调里同步解码：先返回 null（画成带替代文字的占位框，不会再来问），后台解码完再调 `reloadImages(地址列表)`（不传就是全部），视图重新询问这些图并重新排版。`setText` 会让引擎忘掉以前的图，新文字里的图都会重新询问（列表复用视图时不会画成空框）。

宽表格变卡片：`tableCards`（两个视图和 `MdTextBlock` 默认 `MdEngine.CARDS_NARROW`；引擎的 `md_set_table_cards`，默认关；Swift `MDEngine.setTableCards`）。内容区窄于约 28 个字（竖屏手机）、表格又比它宽时，每行画成一张卡片：第一列在顶部（表头底色、加粗），其余逐条「表头　内容」，表头一栏最多占四成宽，卡片太窄时表头放在内容上面；合并的格子在它跨过的每一行都显示。编辑时也一直是卡片（v0.51.2 起；以前光标进表格会变回普通表格）。可编辑的视图里空格子也显示（只有表头、内容空着），点了就能填；第一张卡片里的表头就是表头那一行，点了能改，后面的卡片只是重复它，点上去光标进旁边的内容。只读时空格子不显示。格子里的文字照常能选、能查找。`CARDS_NEVER` 关掉，`CARDS_ALWAYS` 宽屏上也用。

外观：`MdEngine.setThemeColor(MdThemeColor.TEXT…, argb)`、`setThemeValue(MdThemeValue.LIST_INDENT, 点)`、`setHeadingScales` / `setHeadingGaps`（1~6 级，× 正文字号）、`setFontFamily(mono, "字体族列表")`、`resetTheme()`，和 macOS 的同名接口对应，换深浅色后仍保留；改完视图要 `relayout(force = true)`，`MdTextBlock` 要 `relayout()`。

公式检查：`MdEngine.mathError(tex, display)`（静态方法，不用建引擎；C 接口 `md_math_check`，Swift `MDEngine.mathError`）：RaTeX 能排时是 null，排不出来时是它的报错原文。

点按位置：视图的 `positionAt(x, y)`（视图像素）给出点到的字的原文 UTF-16 位置，不在字上时是 null。

文字底色：`setHighlights(listOf(范围 to ARGB 颜色))`（`MdEngine` 和视图都有，范围是原文的 UTF-16 位置，和 macOS 的 `setHighlights` 一样），不跟着编辑移动，给只读视图用。

选中菜单：`selectionMenuItems = { start, end -> listOf("高亮" to { … }) }`，选中文字时按原文的 UTF-16 范围现算，排在视图自己的几项后面；点了先关菜单再执行。`selectable = false`：视图不处理任何触摸（不选词、不出把手、不点链接、不横扫表格），点按和长按交给父视图（习题选项整块点选）。

`MarkdownView` 的接口：`setText`（不算用户改动）、`text`、`editable`（关掉是只读：点链接打开）、`revealMarkers`、`onTextChange`、`onSelectionChange`、`onLinkClick`、`images`（按图片地址给 `Bitmap`）、`MdSvg`（安卓系统没有 SVG 解码器，用 AndroidSVG 库：`MdSvg.decode(输入流)` 给出按矢量画的 `Drawable`，尺寸是 SVG 写的宽高，没写时用 viewBox，都没有时 300 × 150；在 `imageDrawable` 里遇到 `MdSvg.isSvg(地址)` 时用它）、`MdVault`（和 macOS 的 `MDVault` 同一套规则：笔记库里按文件名找图片，在 `images` / `imageDrawable` 里文档旁边找不到时用）、`imageDrawable`（按地址给 `Drawable`，比 `images` 先问；`ImageDecoder.decodeDrawable` 解出的 GIF / WebP 动图在屏幕上时播放，系统关了动画时不动）、嵌入笔记和整段 HTML 里的文字长按选词，菜单里复制（没有把手；`engine.asideSelection`）、`onImageClick`（`MdImageClick`：图片编号、地址、在视图里的位置；只读时单击、编辑时双击；返回 false 或不设时用内置的全屏查看器 `MdImageViewer`：双指缩放、拖动、双击放大、单击或返回键关闭）、`resolveWiki` + `reloadWiki()`（`[[目标]]` 在不在、显示什么、悬停提示：`MdWikiInfo`；不在的画成灰色；接鼠标或手写笔时悬停显示提示、链接上是手形指针）、`resolveLink` + `reloadLinks()`（普通链接 `[文字](地址)`、`<地址>`：`MdLinkInfo` 的 `exists`、`tooltip`、`icon`（`Drawable`，画在链接文字前面一个字大小的方块里）、`iconTint`（ARGB，给了就把图标染成这个颜色，null 保留图标本来的颜色）；`MdTextBlock` 也有）、`collapseLinkUrls` + `onLinkUrlClick`（编辑时地址收成一个链接图标，规则同 macOS；点图标给 `MdLinkUrlClick`：整段 `(…)` 和地址的 UTF-16 范围、地址原文、图标在视图里的像素矩形；用 `replace(urlStart, urlLength, 新地址)` 写回）、`replace(start, length, text)`（宿主替换一段文字，一步撤销）、`resolveEmbed` + `reloadEmbeds()`、`onTagClick`、`drawsBackground`、`relayout()`、`scrollToY()`、`contextAction()`（剪切、复制、粘贴、粘贴为纯文本、全选）、`close()`（释放引擎）；更多功能在 `view.engine`（`MdEngine`：选区、命令、撤销、表格操作、折叠、中英文间距、整理列表……）。
视图自己滚动（不要放进 ScrollView），横扫宽表格、宽公式时滚动它们；单击放光标并弹出键盘（只读时打开链接），光标下有把手可以拖动（4 秒后或打字时隐藏）；长按或双击选中一个词，选区两端有把手可以拖（拖的时候显示放大镜），松手弹出剪切、复制、粘贴、全选。把手用系统主题的图标；`handles` 给出现在显示的是哪种。

自定义块：`customBlocks = MdCustomBlocks().register("anim", provider)`；`MdCustomBlockProvider` 给出高度（点）和视图，视图用 `MdCustomBlockContext` 写回源码（一次撤销）或把光标放进源码。视图是文字视图的子视图（两个视图都是 ViewGroup），跟着文字滚动；它不处理的点按落回编辑器（光标进源码），从它上面开始的竖向拖动由编辑器滚动。源码一改就换新视图。

查找替换：视图的 `find(query, caseSensitive, inSource = false)`（按显示出来的文字找：跨格式也能找到，隐藏的标记、链接网址不算，所以每个匹配都能高亮；`inSource` 按原文找。返回匹配数，选中光标后第一个并滚过去，高亮由引擎画）、`findNext(backwards)`、`findStatus`、`replaceFound(with, all)`（各一次撤销）、`endFind()`；外接键盘的 Ctrl+F、Ctrl+G / Shift+Ctrl+G、F3、Ctrl+E 交给 `onFindRequest`；Ctrl+E「用选中文字查找」要取 `engine.selectedShownText`（显示出来的选中文字，`selectedText` 是原文，带着隐藏的标记就找不到了）。库里带一个现成的查找栏 `MdFindBar`（中英文；`attach(view)` 后快捷键也接好），App 也可以自己做。

按标题折叠：安卓上每个可以折叠的标题都在左页边显示三角（`foldArrows`，默认开，触屏没有悬停；引擎的 `md_set_fold_arrows`），点三角或折叠后的「⋯」折叠 / 展开，光标和键盘不动；`onFoldChange` 给出折叠的标题，`engine.folds` / `engine.setFolds` 存取。

剪贴板和外来内容：复制把 Markdown 放上剪贴板，旁边带一份 HTML（贴进别的 App 是排好版的表格、粗体），并在剪贴板说明里做记号（`MarkdownView.MARKDOWN_FLAVOUR`），贴回这些视图时用 Markdown 原文。粘贴、拖入（从别的 App 拖文字、图片进来）、输入法发来的图片（贴纸、GIF）都走安卓 12 的 `performReceiveContent`，由视图的 `onReceiveContent` 处理：网页、文档软件复制来的 HTML 转成 Markdown（`MdEngine.markdownFromHtml`），选单和 Ctrl+Shift+V 有「粘贴为纯文本」；光标在代码块、公式、属性、表格格子里时一律贴纯文本。图片交给宿主：`onPasteImage`（`MdPastedImage`：`uri`、`mimeType`、`fileExtension`；要马上用 `contentResolver.openInputStream` 读，拖入和输入法给的读取权限不长久）返回写进文档的路径，写成 `![](…)`；`onPasteImageMarkdown` 返回的原样写入（`![[a.png]]` 这种）。没设时图片不收，输入法也不会被告知能发图片。宿主自己的 `setOnReceiveContentListener` 优先，剩下的交给视图。长按空白处也有「粘贴」。

属性面板：`propertiesCollapsed`（读写，宿主记住后设到别的文档）、`onPropertiesCollapsedChange`（用户点了三角）、`showsEmptyPropertiesBar`（没有属性的文档顶上显示带「+」的空栏），`engine.addProperty()`；面板标题按 App 语言是「属性」/ Properties。改值、加一项、删一项都在面板里点，和 macOS 一样。

拼写检查（`spellCheck`，编辑视图默认开）：用系统设置里的拼写检查服务（和安卓文本框用的一样，比如 Gboard 的），停止打字或滚动后检查屏幕上的正文（代码、公式、链接地址不查），拼错的词下面画红线；点一下弹出建议、「忽略」（这个视图里不再标）、「添加到字典」（系统有这个设置页时）。中文不标；正在打的词等光标离开再标。`misspelledWords` 给出现在标红的位置，`spellingMenu` 是正在显示的建议菜单。没有拼写检查服务时（比如小米平板默认的搜狗输入法不带）什么都不做。

窗口边缘：从安卓 15 起，App 默认画到状态栏、标题栏和键盘底下，要宿主自己留出位置（演示 App 用 `setOnApplyWindowInsetsListener` 按 `systemBars | displayCutout | ime` 设内边距，视图尊重内边距）。不留的话，文档开头会被标题栏挡住，键盘弹起时光标可能在键盘后面。

读屏（TalkBack）：编辑视图报成可编辑的多行文本框，内容是 Markdown 原文，光标位置就是原文的位置；只读视图报成文本，内容是去掉标记的正文（`engine.readableText`，C 接口 `md_readable_text`：一段、一个标题、一个列表项（带「•」或编号、任务 ☐ / ☑）、一行表格（格子用「, 」隔开）各占一行，代码和公式照原文）。都支持按字 / 词 / 行 / 段移动并报出走过的文字（词按 ICU 分词）、设选区、复制，编辑视图还有剪切、粘贴、整段替换，长文档有翻页；编辑时把文字和选区的变化告诉读屏。

## 网页

`web/` 是一个不依赖任何 npm 包的 ES 模块库（包名 `markdown-engine-native`，`web/package.json`），Rust 核心编成两个版本：标准版 `web/dist/mdcore.wasm`（约 9.6 MB，gzip 后约 4.2 MB，默认）和完整版 `web/dist/mdcore-full.wasm`（约 11.3 MB，gzip 后约 5.1 MB，多了泰文、老挝文、高棉文、缅甸文的分词词典，这几种文字才能在词之间换行）。其他功能两个版本一样，从右往左的文字两个都支持。选完整版：`import { fullWasmUrl } from 'markdown-engine-native/full'`，再 `createMarkdownView(el, { wasm: fullWasmUrl })` / `loadCore(fullWasmUrl)`（完整版的地址单独放在 `src/full.js`：Vite、Rollup、webpack、esbuild 会把源码里出现的每个 `new URL('…', import.meta.url)` 都打进产物，不 import 它的宿主产物里就没有完整版）；`core.complexScripts` 看当前是哪个（C 接口 `md_features()`）。macOS、安卓的库默认带词典（Cargo 特性 `complex-scripts`，`--no-default-features` 去掉）。和 macOS、安卓一样是所见即所得编辑：排版、编辑逻辑都在核心里，网页这层只画 canvas、转发按键 / 输入法 / 鼠标 / 剪贴板。

```bash
bash scripts/build-web.sh        # 离线编出 web/dist/mdcore.wasm 和 mdcore-full.wasm（要 rustup target add wasm32-unknown-unknown；有 wasm-opt 时再压一遍）
bash scripts/fetch-web-fonts.sh  # 第一次：下载随包的开源字体到 web/fonts/（要联网，用 uvx 运行 fonttools 裁出常用字版）
bash scripts/test-web.sh         # 用本机 Chrome（无界面）跑浏览器测试，截图在 target/web-test/
```

试用：在仓库根目录起任意静态服务（如 `python3 -m http.server`），打开 `/web/demo/`。

**编好的网页包**：每个 tag 的 GitHub Release 附 `markdown-engine-native-web-<tag>.tar.gz` 和 `.sha256`（`scripts/package-web.sh <tag>` 打出，同一个 tag 每次打出来一字不差），给没有 Rust 工具链的环境（CI、Docker、GitHub Pages）直接下载。解开就是 `web/` 的内容：`src/`、`dist/mdcore.wasm` 和 `dist/mdcore-full.wasm`、`index.d.ts`、`full.d.ts`、`package.json`、`fonts/`（随包字体和 OFL 许可证；不带 17 MB 的中文完整版，`cjkFull` 在这个包里不可用）。

### 在网页里使用

```js
import { createMarkdownView } from 'markdown-engine-native'

const view = await createMarkdownView(document.getElementById('editor'), {
  fonts: {                                   // 第一次调用时配置整页的字体，之后的视图共用
    fonts: [{ url: '/fonts/LXGWWenKai.woff2' }], // 宿主的网页字体（TTF / OTF / TTC / WOFF / WOFF2）
    body: ['LXGW WenKai'], mono: [],          // 可选：正文 / 代码用哪些字体族，靠前的优先
    local: 'granted',                         // 用户允许过就读本机字体（Chrome / Edge）
    bundled: '/md-fonts/',                    // 随包字体放在哪（把 web/fonts/ 拷过去）；false 不用
  },
  wasm: '/md/mdcore.wasm',                   // 可选：默认是 src/ 旁边的 ../dist/mdcore.wasm；完整版用 full.js 的 fullWasmUrl
  dark: false, fontSize: 16, editable: true,
  dialect: 'joplin',                         // 可选：按 Joplin 的 Markdown 读（默认按 Obsidian），见下
})
view.setText(markdown)                       // 不算用户修改
view.onTextChange = (text) => save(text)     // 用户改了：给出新全文
view.resolveImage = (url) => url.startsWith(':/') ? resourceUrl(url.slice(2)) : url
```

视图铺满容器（容器要有高度），自己滚动。宿主接口和 macOS / 安卓的对应：`text` / `setText`、`selection` / `select`、`replace`（一步撤销，工具栏按钮用）、`insert`、`undo` / `redo`、`setEditable`、`setDark`、`setFontSize`、`setThemeColor`、`setPage`、`scrollToPosition`、
`onTextChange`、`onSelectionChange`、`onLinkClick`（⌘ / Ctrl 点击，只读时普通点击；返回 true 表示处理了；没处理的：页内锚点 `[x](#标题)` 滚到那个标题（`engine.findHeading`：标题文字、GitHub / Joplin 的锚点名、百分号编码的都认），网址、裸域名在新标签页打开）、`onTagClick`、`onImageClick`、`onFoldChange`、`onFind`（⌘/Ctrl+F、G、E）、`keyInterceptor`、
`resolveImage`（图片从哪里读：返回网址、`Blob`、`HTMLImageElement`、`ImageBitmap` 或 canvas，可以是 Promise；不设时按 `baseUrl` 解析相对地址）、`resolveWiki`、`resolveEmbed`（在 `setText` 之前设）、`onPasteImage`（粘贴 / 拖入的图片交给宿主存，返回写进 `![](…)` 的路径）、
`registerCustomBlock(lang, { height, render })`（自定义块：`render` 返回的元素盖在块上、跟着文字滚动，`ctx.replaceSource` 写回源码，`ctx.setHeight` 画完以后改高度——mermaid 这种异步画的先给估计高度；`height` 也可以返回 Promise）、
`resolveAttachment(target, text)`（附件，Joplin 的显示方式：单独成一行的链接、`<video>` / `<audio>` 交给宿主，返回 `{ height(width), render(width, ctx) }` 时元素放在链接下面——`<video>` / `<audio>` 换成元素——，返回 null 是普通链接；可以返回 Promise；在 `setText` 之前设。C 接口 `md_set_attachments`，作为语言为 `" attachment"` 的自定义块交给宿主）、`tableOp`、`find` / `findNext` / `replaceFound` / `endFind`、`reloadWiki` / `reloadEmbeds` / `reloadImages`、`destroy`。更多功能在 `view.engine`（`MdEngine`：目录、折叠、表格状态、中英文间距……）。
不需要视图的工具函数在 `loadCore()` 返回的对象上：`toHtml(md, dialect)`、`htmlToMarkdown`、`mathCheck`。属性面板的标题默认按浏览器语言是「属性」或 Properties（`propertiesLabel` 选项可改）。

**源码模式**（`mode: 'source'` / `view.setMode('source' | 'live')`，C 接口 `md_set_source_mode`，各平台都能用）：Markdown 原样显示，所有标记都露出，一行接一行、行高一样、没有段落间距，空行占一整行；标题不放大，表格、公式、图片、勾选框都是原文；不排版，也不向宿主要图片、附件、自定义块。按引擎自己的解析结果着色（和实时预览同一套读法，Joplin 模式也一样）：标题加粗，标记用标记色，链接、网址、行内代码、公式、列表标记、HTML 标签、注释各有颜色，围栏代码块按语言着色。原地切换：文字、撤销历史、选区都不变，光标所在行停在屏幕上原来的位置，不算修改（不触发 `onTextChange`）。字体 `sourceFont: 'mono' | 'body'`（`md_set_source_options`），当前行底色 `highlightCurrentLine`（颜色 `MD_THEME_CURRENT_LINE`）。源码模式下 Tab 在光标处插入 Tab，Shift+Tab 整行反缩进；两种模式下选中多行时 Tab / Shift+Tab 整块缩进（每行一个 Tab，反缩进去掉一个 Tab 或最多 4 个空格）。目录照样按 Markdown 读。
**HTML 笔记**（`dialect: 'html'`，`MD_DIALECT_HTML`）：不当 Markdown 解析，只有源码模式，按 HTML 着色。
编辑的小功能（两种模式都有）：选中后打 `*` `_` `~` `=` `` ` `` `$` 和括号、引号就包起来；全角的（【「《“‘ 也包，打出的是右引号 ” / ’ 时按整对包；全角符号打字时也自动配对，`autoPairFullWidth: false`（`md_set_auto_pair_wide`）关掉（有选区时照样包）。网页视图的 ⌘B / Ctrl+B、⌘I / Ctrl+I 用 `**` / `*` 包选区，没有选区时插入一对、光标放中间。`placeholder` 是空文档时显示的提示文字。

**列表外的勾选框**（`InlineKind::Checkbox`，各平台都有，不用改宿主代码）：`[ ]`、`[x]`、`[X]` 前面是行首 / 格子开头 / 空白 / 非 ASCII 字符（中文），后面是结尾 / 空白 / 非 ASCII 字符时，画成和任务列表一样的方框：表格格子里的 `| [x] |`、段首的 `[ ] 待办`、句中的 `完成 [x]` 都算；`a[x]`、`[x](地址)`、定义过的 `[x]` 引用链接不算。点方框切换 `[ ]` ↔ `[x]`（只读时不能点），光标挨着时露出原文；导出 HTML 是 `<input type="checkbox" disabled>`，查找按原文 `[x]` 找。Joplin 模式不认（Joplin 只有列表里的任务）。

**Joplin 模式**（`dialect: 'joplin'`，C 接口 `md_set_dialect(e, MD_DIALECT_JOPLIN)`，各平台都能用，要在设正文之前设）：按 markdown-it 加 Joplin 默认插件的读法——不解析 Obsidian 的 `#标签`、`%%注释%%`、`[[双链]]` / `![[嵌入]]`、提示框、表格里的 `<` / `^` 合并、`![a|300]` 尺寸；任务方框只认无序列表；自动链接按 Joplin 的 linkify 设置（关掉了模糊识别）：只认带协议的网址（`http://`、`https://`、`ftp://`、`file:`、`mailto:`），也认引号、方括号后面的，`www.`、裸域名、裸邮箱不是链接；表格后面紧跟的不带 `|` 的行算表格的一行（GFM）。下面这些是 CommonMark 本来的规定，两种模式都照做：链接文字里不再识别网址（`[https://x](https://x)` 是一个链接）；引用块的懒续行、HTML 实体（`&nbsp;` `&lt;` `&#x4e2d;`，光标在上面时露出原文）、段首全角空格保留、顶层段落后面的空列表项不打断段落、`- [x] 1. 文字` 是方框加文字、标记后面多空格的列表项下面缩进 4 列的标记不算新项（照 markdown-it）。网址里百分号编码的 UTF-8 显示成文字（`%E7%8E%8B` → 王）。代码块和正文里的 Tab 按每 4 列一个制表位显示成空白（各平台都是），光标一步跨过。

**从右往左的文字**（各平台都有，`bidi.rs`）：每个段落、标题、列表项、引用块、表格按自己第一个有方向的字母定方向（和 HTML 的 `dir="auto"`、GitHub、Obsidian 一样）：阿拉伯文、希伯来文、波斯文、乌尔都文从右往左，别的从左往右；段落里混排的英文、数字按 Unicode 双向算法排（parley 做）。从右往左的块：文字靠右，列表的圆点、编号（显示成 `.1`，和浏览器一样）、任务方框、引用块和提示框的竖条放右边，表格第一列在最右边（`:--` / `--:` 仍按页面的左右对齐），比版心宽的表格一开始显示最右边、往左滑看后面的列，标题的折叠箭头在右边距。代码块、公式始终从左往右。没有字母的行（空行、只有数字）跟着外面的方向，最外层是文档的默认方向：`direction: 'rtl'`（网页）、`setDefaultRightToLeft`（Swift / 安卓）、`md_set_default_rtl`，默认从左往右；源码模式每行按自己的字母定方向。←、→ 按屏幕上的方向走（阿拉伯文里 → 往回）；⌘← / ⌘→ 到这一行屏幕上的左端 / 右端（新命令 `MD_LINE_LEFT` / `MD_LINE_RIGHT`），Home / End 仍是行首 / 行尾。泰文、老挝文、高棉文、缅甸文不用空格分词，按 ICU4X 的词典在词之间断行（parley 的 `complex-scripts`，约 1.8 MB，gzip 后约 0.9 MB；网页只在完整版 `mdcore-full.wasm` 里有，标准版里这几种文字只在空格处换行），双击选词、⌥← / ⌥→ 都按词（这个两个版本都有）。

用 Vite 时：把这个包当本地依赖（`"markdown-engine-native": "file:<检出目录>/web"`），并在 `optimizeDeps.exclude` 里写上它（预打包会改掉 `import.meta.url`，找不到 wasm）；或者像上面一样显式给 `wasm` 和 `bundled` 的地址，把 `web/dist/mdcore.wasm`（或 `mdcore-full.wasm`）、`web/fonts/` 放进 `public/`。

### 字体

引擎自己排版，要拿到字体文件的原始数据；浏览器不给网页读系统字体和 CSS 字体的数据，所以字体都要注册给引擎（`md_fonts_register`，所有引擎共用）。来源按优先顺序（靠前的字体族排在前面）：

1. **宿主配置的网页字体**：`fonts: [{ url } | { data }]`，支持 TTF、OTF、TTC、WOFF（浏览器自带的解压）和 WOFF2（核心里用 [wuff](https://github.com/nicoburns/wuff) 解开，只在网页版里有；macOS / 安卓的 `md_fonts_register` 不收 WOFF2）。
2. **本机字体**：Chrome / Edge 的 Local Font Access（`queryLocalFonts`）。`local: 'granted'` 只在用户以前允许过时直接用；第一次要在点击事件里调 `fonts.useLocalFonts({ prompt: true })`，浏览器会问一次。每种用途（英文、中文、等宽）各挑一个已安装的字体族，只读常规、粗体、斜体。
3. **随包的开源字体**（`scripts/fetch-web-fonts.sh` 下载，SIL OFL 1.1）：Inter、JetBrains Mono、Noto Sans SC（默认是 GB 2312 常用字版，约 4~5 MB；`bundled: { cjkFull: true }` 用完整版约 17 MB）、Noto Sans Symbols 2（符号）。只加载前两种来源没覆盖的用途。

**其他文字的字体**（`scripts`，默认开）：阿拉伯文（也用于波斯文、乌尔都文）、希伯来文、泰文、老挝文、高棉文、缅甸文、天城文、孟加拉文、泰米尔文、格鲁吉亚文、亚美尼亚文，文档里用到才读（视图在 `setText` 和改动后调 `fonts.coverText(text)`）：先找本机装的（允许读本机字体时，如 Geeza Pro、Arial Hebrew、Thonburi、Segoe UI、Nirmala UI），没有就加载随包的 Noto Sans（每种 0.1~0.8 MB，共约 4.4 MB）。韩文只用本机字体（随包的太大）。`scripts: false` 关掉。

浏览器里没有系统的缺字替换，所以每个字体族列表最后都接一个符号字体（本机的 Apple Symbols / STIX Two Math / Segoe UI Symbol 等，找到第一个就用；或随包的 Noto Sans Symbols 2），`▸`、`✓`、箭头这类正文字体没有的符号用它画。随包的 Noto Sans Symbols 2 没有 `⟹` 这类长箭头：只用随包字体时正文（Inter）有，代码里会缺。

各平台的核心排版也一样：引擎只在字体族列表里找字，所以排版时在正文、代码的列表（内置的或宿主设的）最后自动接上 `fonts::SYMBOL_FAMILIES`（Apple Symbols、STIX Two Math、Segoe UI Symbol、Cambria Math、Noto Sans Math / Symbols / Symbols 2、DejaVu Sans，没有的跳过），公式缺字时也找它们。SF、SF Mono、Menlo、苹方都没有 `⟹`，靠这个才不画成方框。

正文和代码的字体族列表由 `fonts.bodyFamily` / `monoFamily` 拼好交给引擎（`md_theme_set_family`）；字体变了视图自动重新排版。canvas 不能按字形编号画字，所以每个字形按引擎给的轮廓（`md_glyph_outline`）画成路径，每个字形只取一次轮廓，位置和断行与引擎排的完全一致。

### 网页上的输入

隐藏的 textarea 放在光标处接收打字、输入法（组字走 `compositionupdate` → `md_set_marked_text`，上屏 → `md_insert_text`）和剪贴板，所以 Chrome、Edge、Firefox、Safari 的输入法都能用，候选窗跟着光标。快捷键按系统：macOS 用 ⌘（⌥ 按词移动，⌘← / → 行首行尾，⌘↑ / ↓ 文首文尾，也有 Ctrl+A / E 这些），其他系统用 Ctrl。复制时剪贴板里放 Markdown 原文、一份 HTML 和自己的类型 `text/x-markdown-engine`（贴回这些视图时用原文）；从网页、Word、Google 文档粘贴的 HTML 转成 Markdown，Shift 粘贴是纯文字。

### 测试

`scripts/test-web.sh`（`scripts/test.sh` 在装了 Chrome 时也会跑）：node 脚本（`web/test/run.mjs`，只用 node 自带的功能）在 127.0.0.1 上起静态服务、启动无界面 Chrome，经调试协议：

- 浏览器里的单元检查：WOFF / WOFF2 解包、字体注册、字形轮廓、转 HTML、公式检查；
- 宿主接口检查：设正文不算修改、插入 / 撤销 / 替换、复制剪切（三种格式）、粘贴 HTML / 原文 / 图片、⌘ 点击链接和 `[[…]]` 和标签、只读、`[[…]]` 解析、嵌入笔记、图片、自定义块和写回、查找替换、换字号重新排版；
- `tests/editing/*.cases`：按键用 `Input.dispatchKeyEvent`（真实的 keydown → 视图的按键处理），打字是带文字的按键，`<Marked:…>` 用 `Input.imeSetComposition`（并检查引擎里确实是组字状态），`<Commit:…>` 用 `Input.insertText`，`<Paste:…>` 是粘贴事件；每步检查光标有位置，最后检查结果和撤销到底；
- 截图：样张的浅色、深色、编辑时，和每帧的绘制耗时。

### 还没有做的（网页）

触屏上的长按选词和选区把手、读屏、拼写检查、属性面板里直接改值、大图查看器、GIF 动图、彩色 emoji（emoji 字体没有轮廓，现在画不出来）。Firefox 和 Safari 没有自动测试（只在 Chrome 上跑），手动试过再说。

## 编译（macOS）

需要 macOS 15+、Xcode、Rust（`aarch64-apple-darwin`）、[xcodegen](https://github.com/yonaskolb/XcodeGen)。

```bash
scripts/fetch-deps.sh     # 第一次：下载 Rust 依赖（之后的编译都离线）
scripts/build-macos.sh    # 单元测试 + Rust 静态库 + macOS App
open demo/macos/build/Build/Products/Debug/MdDemo.app
```

`demo/macos/project.yml` 里的 `DEVELOPMENT_TEAM` 是作者的开发者账号，自己编译时换成你的（或在 Xcode 里改签名设置）。

App 底部一栏显示排版、绘制耗时，以及新排 / 重新断行的段落数；工具栏「样张」可以换成 ×20、×100 的大文档测速度。

## 测试

```bash
scripts/test.sh
```

引擎单元测试 + `tests/editing/*.cases` 编辑场景。同一批场景跑两遍：直接调用引擎一遍，把合成的按键事件送进真实的编辑器视图一遍。
场景的写法和每一步自动检查的内容见 [docs/TESTING.md](docs/TESTING.md)。改编辑行为时先写场景、确认它失败，再改代码；期望的行为以 Obsidian / Typora 为准。

## 调试工具

```bash
B=demo/macos/build/Build/Products/Debug/MdDemo.app/Contents/MacOS/MdDemo
$B --snapshot out.png [--file doc.md] [--width 820] [--from 0] [--height 2400] [--dark] [--find 文字 --around-caret] [--cjk-spacing]
                     [--hscroll 400 --hscroll-at 表格里的文字]   # 把这张宽表格横向滚动 400 点
                     [--search 文字]                              # 查找：高亮所有匹配
$B --compare out.png                         # 同一段文字：系统 Core Text 与引擎上下对比
$B --keytest "find:文字|key:return|type:abc" # 合成按键送进编辑器视图，打印光标附近的源码
$B --cases tests/editing                     # 只跑真实按键路径的场景
target/aarch64-apple-darwin/release/mdbench samples/demo.md 720 20   # 计时：宽 720，样张 ×20
```

创建 `~/Library/Logs/MarkdownEngineNative-input.log` 后，用到这个包的 App 都会记录每次按键走的路径（keyDown / doCommand / insertText / setMarkedText / unmarkText），还有 setText、焦点进出（becomeFirstResponder / resignFirstResponder）、`setMarkedText` 之后没有组字文字（`setMarkedText left no marked text`）。每行时间后面是编辑区视图的编号（`v6000…`），一个 App 里有几个编辑区时据此分开。

C 接口的每个函数都包在 `catch_unwind` 里：引擎出错（panic）时这次调用返回空值，App 不崩。出过的错记在 `md_take_panic`（Swift：`MDEngine.takePanics()`）里，`MarkdownEditorView` 每次改动后取出来写进系统日志（`MarkdownEngineNative: engine panic`）和上面的输入日志（`panic in ffi.rs:行号: 出错位置: 内容`）。打字、输入法、按键命令出错后整篇重新解析排版，免得正文和排版对不上。

拿到一份输入日志，可以从空文档开始一步步回放进引擎，看哪一步和日志记的组字状态对不上：

```bash
IME_LOG=~/Library/Logs/MarkdownEngineNative-input.log cargo test --offline --release -p markdown-engine-native --test ime_replay -- --nocapture
```

## README 的预览图

英文 README 用 `docs/images/en/`，中文 README 用 `docs/images/zh/`，样张分别是 `samples/showcase.en.md` 和 `samples/showcase.zh.md`（物理学的方程；内容改了要重新找分界：「预览」到 QED 一节为止，「深色」从物理常数开始）。

```bash
for L in en zh; do
  S=docs/images/$L; F=samples/showcase.$L.md
  CUT=$([ $L = en ] && echo 672 || echo 648); FIND=$([ $L = en ] && echo "bold**" || echo "中英文混排**")
  $B --snapshot $S/preview.png --file $F --width 860 --height $CUT
  $B --snapshot $S/dark.png --file $F --dark --width 860 --from $CUT --height 840
  $B --snapshot $S/editing.png --file $F --width 860 --find "$FIND" --height 230
done
```

## 许可证

MIT 或 Apache-2.0，任选其一。依赖都是 MIT 或 MIT / Apache-2.0；RaTeX 带的 KaTeX 字体是 SIL OFL 1.1。
