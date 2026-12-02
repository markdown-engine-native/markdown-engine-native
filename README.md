# markdown-engine-native

从零写的跨平台 Markdown 引擎。方案调研见 [docs/RESEARCH.md](docs/RESEARCH.md)。

现在是**验证 demo**：Rust 核心负责解析、排版、编辑逻辑、生成绘制命令，macOS 外壳用 Core Text 把命令画出来、
转发按键和输入法。能所见即所得编辑（Typora / Obsidian 式，光标处显示标记），支持公式（RaTeX）、表格、图片。
进展和实测结果见 [docs/DEMO-RESULTS.md](docs/DEMO-RESULTS.md)，测试见 [docs/TESTING.md](docs/TESTING.md)。

## 目录

| 路径 | 内容 |
|---|---|
| `crates/mdcore` | Rust 核心：`parse.rs` 解析（演示用的子集）、`layout.rs` 排版与缓存、`math.rs` 接 RaTeX、`paint.rs` 绘制命令、`ffi.rs` + `include/mdcore.h` C 接口 |
| `crates/mdcore/src/bin/mdbench.rs` | 不开界面的计时程序 |
| `demo/macos` | macOS 演示 App（xcodegen 生成工程） |
| `samples/demo.md` | 样张：中英混排、表格、公式、列表、callout、代码块 |
| `tests/editing/*.cases` | 编辑场景（引擎层和真实按键路径各跑一遍），见 [docs/TESTING.md](docs/TESTING.md) |
| `scripts/` | `fetch-deps.sh` 下载依赖（只在第一次和依赖变化时运行）；`build-macos.sh` 离线编译；`test.sh` 跑全部测试 |

## 编译（在 Mac 上）

```bash
scripts/fetch-deps.sh     # 第一次：下载 Rust 依赖，生成 Cargo.lock
scripts/build-macos.sh    # 单元测试 + Rust 静态库 + macOS App
open demo/macos/build/Build/Products/Debug/MdDemo.app
target/aarch64-apple-darwin/release/mdbench samples/demo.md 720 20   # 计时：宽 720，样张 ×20
```

App 底部一栏显示排版、绘制耗时，以及新排 / 重新断行的段落数；点一下某个块，显示它对应的源码位置。
工具栏「样张」里可以换成 ×20、×100 的大文档（每份的每一行都做了区分，缓存不能跨份复用，计时才可信）。
