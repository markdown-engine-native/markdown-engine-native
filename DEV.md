# 开发说明

## 结构

```
Markdown 文字 ──▶ 解析（保留每个标记的源码位置）──▶ 排版（段落缓存、块缓存）──▶ 扁平的绘制命令
                        ▲                                                         │
        按键、输入法、鼠标 ─┘ 编辑命令都在核心里                各平台外壳原样画出来 ◀─┘
```

- **Rust 核心 `crates/mdcore`**：解析、排版、编辑逻辑、生成绘制命令，平台无关。
  文字排版用 [parley](https://github.com/linebender/parley)（字体查找 fontique，整形 harfrust），公式用 [RaTeX](https://github.com/erweixin/RaTeX)。
- **C 接口**：`crates/mdcore/include/mdcore.h`（手写，和 `ffi.rs` 保持一致）。文字位置一律用 UTF-16，和各平台的文本接口一致。
- **平台外壳**：只负责把绘制命令画出来（字形、矩形、路径、图片）、转发按键和输入法、读图片。现在只有 macOS（`demo/macos`，Swift + Core Text）。
- **图片**：核心不读文件、不解码，只把遇到的图片地址交给外壳，外壳读出原始大小告诉核心，再按编号画图（`md_image_*`、`MD_CMD_IMAGE`）。
- **自定义块**：外壳注册围栏语言（```anim 等），核心留出矩形、问外壳要高度，外壳在那里放自己的视图（`md_custom_*`、`MD_CMD_CUSTOM`；macOS 的写法见 `demo/macos/Sources/CustomBlocks.swift`）。
- **链接、目录**：核心只回答「点到的是什么链接」（`md_link_at`）和「有哪些标题、在哪」（`md_outline`、`md_find_heading`、`md_y_of`），打开、跳转由外壳决定。
- **`[[…]]` 解析**：核心把遇到的目标交给外壳，外壳回答在不在、显示什么、悬停提示（`md_wiki_*`）。
- **外观**：页边和栏宽（`md_set_page`）、主题覆盖（`md_theme_set_*`）、只读模式（`md_set_editable(false, …)`）。
- **不需要引擎的工具函数**：公式检查 `md_math_check`、转 HTML `md_to_html`。
- **多个引擎**：系统字体整个进程只扫描一次；不在屏幕上的引擎可以 `md_purge_caches` 释放排版缓存（约 240 KiB → 21 KiB）。
- **编辑方式**：光标所在的结构显示标记（「露出」），其余隐藏；Markdown 文字是唯一的真实数据，显示只是它的一种样子。

设计的来龙去脉见 [docs/RESEARCH.md](docs/RESEARCH.md)，各阶段的实测结果见 [docs/DEMO-RESULTS.md](docs/DEMO-RESULTS.md)。

## 目录

| 路径 | 内容 |
|---|---|
| `crates/mdcore/src` | `parse.rs` 解析、`layout.rs` 排版与缓存、`edit.rs` 编辑命令、`math.rs` 接 RaTeX、`image.rs` 图片、`custom.rs` 自定义块、`links.rs` 链接、`wiki.rs` `[[…]]` 解析、`outline.rs` 目录、`highlight.rs` 代码着色、`html.rs` 转 HTML、`theme.rs` 主题、`paint.rs` 绘制命令、`ffi.rs` C 接口、`testkit.rs` 编辑场景测试 |
| `crates/mdcore/src/bin/mdbench.rs` | 不开界面的计时程序 |
| `demo/macos` | macOS 演示 App（xcodegen 生成工程） |
| `samples/` | 样张 `demo.md` 和它用到的图片 |
| `tests/editing/*.cases` | 编辑场景测试 |
| `scripts/` | `fetch-deps.sh` 下载依赖、`build-macos.sh` 编译、`test.sh` 跑全部测试 |
| `docs/` | 调研报告、实测结果、测试说明、README 里的预览图 |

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
$B --snapshot out.png [--file doc.md] [--width 820] [--from 0] [--height 2400] [--dark] [--find 文字 --around-caret]
$B --compare out.png                         # 同一段文字：系统 Core Text 与引擎上下对比
$B --keytest "find:文字|key:return|type:abc" # 合成按键送进编辑器视图，打印光标附近的源码
$B --cases tests/editing                     # 只跑真实按键路径的场景
target/aarch64-apple-darwin/release/mdbench samples/demo.md 720 20   # 计时：宽 720，样张 ×20
```

创建 `~/Library/Logs/MdDemo-input.log` 后，App 会记录每次按键走的路径（keyDown / doCommand / insertText / setMarkedText）。

## README 的预览图

```bash
S=docs/images
$B --snapshot $S/preview.png --width 860 --height 712
$B --snapshot $S/dark.png --dark --width 860 --from 712 --height 820
$B --snapshot $S/editing.png --width 860 --find "中英文混排" --height 230
```

## 许可证

MIT 或 Apache-2.0，任选其一。依赖都是 MIT 或 MIT / Apache-2.0；RaTeX 带的 KaTeX 字体是 SIL OFL 1.1。
