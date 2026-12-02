# 跨平台 Markdown 引擎：方案调研

> 2026-12-02。起因：swift-markdown-engine（及 fork）一直像在打补丁——排版不够快，表格等复杂内容支持不好。
> 目标：从零写一个可扩展的引擎，给 UniReader、Perch、FreeMind 等用，以后还要支持安卓的所见即所得编辑和 Windows；公式用 RaTeX（已定）。
> 本文先讲结论，再讲依据。文中 crate 版本号是 2026-12-02 在 crates.io 查到的。

---

## 0. 结论

1. **核心用 Rust 写，各平台只写一层薄的原生外壳**（macOS / iOS 用 Swift，安卓用 Kotlin，Windows 用 Rust 或 C#）。主要理由：
   - RaTeX 本身就是 Rust，可以直接作为库链接进来，公式和正文在同一套排版里，不用再经过「C 接口 → JSON → 画成图片」；
   - 2026 年 Rust 的文字排版库已经能用（parley 0.13 / harfrust 0.16 / fontique 0.13），各平台排出来的结果一样；
   - 除了平台界面以外的部分（解析、排版、表格、编辑规则、动画块引擎）只写一份。现在动画块 Mac 一份 Swift、安卓一份 Kotlin，加起来约 1.7 万行，要靠向量测试保持一致。
2. **不再借用系统的文本控件**（TextKit / 安卓 TextView）。现在打补丁的感觉，根子是把表格、公式、动画块做成图片，塞进一个只认识字符的文本系统。新引擎自己排版、自己画、自己算点击位置，表格单元格就是普通的文字区域。
3. **代价是**：离开 NSTextView 以后，输入法、选区显示、拼写检查、Writing Tools、无障碍都要自己接，而且每个平台各接一次。这部分的工作量比解析器和排版大。所以**先做只读显示（不涉及输入法），再做编辑**。
4. 动手前先做 6 个验证小样（§9）。最关键的两项：苹方 / SF 用 Rust 排版、用 Core Text 画出来和系统原生是否一样；中文输入法在自绘视图里是否顺。

---

## 1. 现状：为什么会觉得是在打补丁

下面都是从现有代码和文档里查到的（swift-markdown-engine 的 fork 约 3 万行 Swift；UniReader 的 `project.yml` 注释和 `docs/agents/PITFALLS.md`）。

| 现象 | 根子 |
|---|---|
| 表格画成一整张 `NSImage`，源码在文本里压成零宽，只留一个拉宽成整张表的锚点字符。于是：拖选要专门扩到整块（`RenderedBlockSelection`）；编辑单元格要另开一个编辑框盖在上面（`NativeTextView+TableCellEditing.swift` 792 行）；宽表格要单独的横向滚动覆盖层（`WideTableOverlay.swift` 597 行）。覆盖层先设 frame 后登记，导致无限递归崩溃（`xvan.12`）；手势判给谁不对，导致触控板惯性丢失（`xvan.2`）。 | 文本系统里只有字符，表格只能伪装成一个字符 |
| 行内公式是图片附件：第一个字符带图片和字距，其余字符压成零宽。踩过的坑：基线偏移正负号写反（公式飘起来）；列表 / 引用的固定行高要为公式单独解除；按墨迹裁切；PNG 存磁盘缓存，每改一次就要换缓存键（v3、v4）。 | 同上 |
| 隐藏的 Markdown 标记其实是「缩成很小的字号」，仍然占位置，参与选区和光标移动。 | 同上 |
| TextKit 2 的私有行为：只要有代码问一次 `layoutManager`，整个视图就降级成 TextKit 1，公式、表格、列表圆点全部消失；选中高亮由系统私有视图画，不经过 `drawBackground`。 | 依赖系统控件，行为不在自己手里 |
| 速度：打字每个字 7~12ms（17K / 52K 字的笔记）。60Hz 一帧是 16.7ms，120Hz 一帧是 8.3ms。45K 字整篇替换 390~450ms。拖动改宽度要专门做「只排屏幕上那一段」。 | TextKit 的属性串模型，加上各种图片重画 |
| 公式：SwiftMath 不认的命令要在 App 里一条条改写（`LatexCompat`、`LatexTables`）。现在正换 RaTeX，但走的是 C 接口 → JSON 字符串 → Swift 解码 → 画成 `NSImage` → 存 PNG。 | 公式引擎和文字排版是两套东西 |
| 跨端不一致：安卓用 Markwon + JLaTeXMath + 自己切段（约 670 行），和 Mac 结果对不上（例如 JLaTeXMath 不认 `\xlongequal`，只好要求 Agent 换写法）。动画块引擎 Mac 8,942 行 Swift、安卓 8,467 行 Kotlin 逐行照抄，靠 224 组向量测试保持一致。 | 每个平台各写一套 |
| 维护：三个 App 钉在三个不同的 fork 版本（UniReader 现在指向本地 worktree，上一个正式版本是 `0.15.0-xvan.12`；Perch `0.15.0-xvan.2`；FreeMind `0.14.0-xvan.1`），还要定期 rebase 到上游。 | 不是自己的项目，改动要迁就上游结构 |

**结论**：问题不在某一个 bug，而在结构上——文本系统只认识字符，别的东西都得伪装成字符。新引擎要把「块」（段落、表格、公式、动画……）当作同等地位的东西来排版。

---

## 2. 新引擎要满足什么

| 项 | 要求 |
|---|---|
| 平台 | macOS（现在就要）、安卓（编辑，所见即所得）、Windows；iOS、网页（Jasper 是 Rust + 浏览器）顺带支持 |
| 数据 | **Markdown 文字是唯一真源**（同 UniReader 现在的规则，和 Obsidian 兼容）。渲染只是文字的一种显示方式 |
| 两种用法 | 编辑器（笔记、便签、思维导图备注）；只读显示（Agent 面板、笔记气泡、习题正文） |
| 表格 | 直接在表上编辑；中文按版面宽度折行；宽表格横向滚动；单元格里能放公式、链接 |
| 公式 | RaTeX |
| 扩展 | 语法、样式、渲染、可交互的块（```anim 分步演示、```grapher 3D 图） |
| 速度 | 打字、整篇替换、改宽度的耗时不随文档变长而增加 |

---

## 3. Swift 还是 Rust

### 3.1 候选方案

| 方案 | 苹果平台 | 安卓 | Windows | 接 RaTeX | 评价 |
|---|---|---|---|---|---|
| **A. Swift 重写，自己用 Core Text 排版** | 最顺手 | Swift 6.3（2026-03）起有官方安卓 SDK，但安卓上没有 Core Text，要另接 HarfBuzz / ICU 等 C 库；界面仍要 Kotlin 写 | Swift 能编译，同样没有 Core Text | 仍走 C 接口 + JSON | 苹果上最省事；跨平台等于再写一套排版 |
| **B. Rust 核心 + 各平台原生外壳** | 外壳 Swift | 外壳 Kotlin | 外壳 Rust（windows-rs）或 C# | 直接作为库链接 | **推荐** |
| C. Kotlin / Compose Multiplatform | 要把整个界面框架带进来，和现有 AppKit / SwiftUI App 嵌不到一起 | 最顺手 | 走 JVM | JNI | 不适合嵌进现有 App |
| D. 网页编辑器（CodeMirror / ProseMirror + WebView） | — | — | — | 用 KaTeX | 违反「App 不带网页」；动画块方案（`ANIM-BLOCK-PLAN.md`）里已经否掉 |
| E. Flutter | 同 C | | | | 同 C |
| F. C++ | 能做 | 能做 | 能做 | C 接口 | 没有比 Rust 多出来的好处，RaTeX 又是 Rust |

### 3.2 选 Rust 的理由

1. **RaTeX 直接链接进来。** 用 `ratex-parser` + `ratex-layout` 拿到 `DisplayList` 结构体（单位 em；字形用「KaTeX 字体名 + 字符码」表示；另有线、矩形、路径）。转换成引擎自己的绘制命令就行：
   - 行内公式作为 parley 的 `InlineBox` 放进段落。`InlineBox` 有 `baseline` 字段，正好放 RaTeX 给的 height / depth，基线天然对齐；
   - 块公式作为一个独立的块；
   - 公式字形和正文字形走同一条绘制路径：放大不糊，不用存 PNG，颜色跟主题实时变。
2. **排版库够用了**（2026-12 实查）：

   | crate | 版本 | 作用 |
   |---|---|---|
   | `parley` | 0.13.0 | 富文本段落排版：整形、断行、双向文字、对齐；支持行内盒子（带基线、纵向对齐）；带编辑辅助（光标、选区几何、输入法组字区间 `set_compose`、`ime_cursor_area`）。宽度变了只重新断行、不用重新整形 |
   | `harfrust` | 0.16.2 | HarfBuzz 官方组织维护的 Rust 移植。其 README 称在常见字体上比 C 版 HarfBuzz 慢不到 25% |
   | `fontique` | 0.13.0 | 系统字体枚举与回退：苹果用 Core Text，Windows 用 DirectWrite，安卓读 `fonts.xml`，Linux 用 fontconfig |
   | `skrifa` | 0.50.0 | 读字体文件（字形轮廓、度量），供 KaTeX 字体按字符码查字形 |
   | `icu_segmenter` | 2.4.0 | Unicode 断行 / 分词规则（中日韩按字断行、网址不乱断），parley 已经用它 |
   | `tiny-skia` | 0.12.0 | 纯 CPU 光栅化，用来在 Linux 上出测试样张 |
   | `accesskit` | 0.25.2 | 跨平台无障碍树（macOS 0.27.2、安卓 0.9.1 适配层已发布） |
   | `uniffi` | 0.33.0 | 同时生成 Swift / Kotlin 绑定，支持由外部语言实现 Rust trait |

   旁证：Zed 编辑器（Rust）就是自己排版、按平台画字；linebender 的 Xilem / Blitz 用 parley 做界面和网页排版；已经有人用 parley 做 Markdown 编辑器（writ，按行独立排版、只排视口附近）。
3. **一份代码。** 解析、排版、表格算法、点击位置、编辑规则（列表续行、自动配对、表格增删行列）、撤销、动画块引擎都只写一次。安卓那份 8,467 行的 Kotlin 动画引擎可以删掉，向量测试变成 Rust 单元测试。
4. **测试方便。** 排版结果与平台无关，可以在 Linux 上直接出 PNG 样张做比对（本实例就是 Linux），CI 也便宜。
5. **网页也能用。** 编译成 WASM，配 `<canvas>` 就能给 Jasper 或网页阅读器用（RaTeX 自己也是这么做的）。
6. 你已经在写 Rust 项目（ghostty-latex、jasper）。

### 3.3 代价（要提前认清）

1. **平台的文本服务都要自己接**，每个平台一次：

   | 能力 | macOS | 安卓 | 说明 |
   |---|---|---|---|
   | 输入法 | `NSTextInputClient` | `InputConnection` | 组字（marked text）、候选框位置、听写、emoji 面板 |
   | 选区、光标显示 | 自己画 | 自己画选区手柄、放大镜 | iOS 有 `UITextInteraction` 可以借用系统手柄 |
   | 拼写检查 | 主动调用 `NSSpellChecker` | `SpellCheckerSession` | 代码 / 公式 / 链接里不检查（现在引擎已有这条规则） |
   | Writing Tools | `NSWritingToolsCoordinator`（Apple 专为自定义文本视图提供，部分方法 macOS 15.2 起；官方示例要 15.4） | — | 开发者论坛有人报「预览里点替换走的是 `insertText:`，不走协调器回调」，要实测 |
   | 无障碍 | AccessKit macOS 适配层 | AccessKit 安卓适配层 | iOS 适配层 2025-11 起在做，可编辑文本还没支持 |
   | 查找 | `NSTextFinder`（实现 `NSTextFinderClient`） | 自己做 | |

2. **构建链变长**：XCFramework、cargo-ndk、绑定生成、跨语言调试。RaTeX 已经有一套现成的打包脚本可以照着做。
3. **字体要验证**：fontique 在苹果上用 Core Text 枚举字体，再扫 `Library/Fonts` 目录补漏。苹方、SF 能否被读到、排出来是否和系统一致，要先做小样（§9 S1）。不行的话，后备方案是在苹果平台上把「整形」换成调用 Core Text（Zed 就是按平台分别用 Core Text / DirectWrite / cosmic-text），排版其余部分不变。
4. **安卓最低版本**：`Canvas.drawGlyphs`（直接画字形 id）是 API 31 才有的，UniReader 安卓现在 `minSdk = 26`。要么提到 31，要么 26~30 用 Rust 自己光栅化后贴图（慢一些，观感也和系统字不完全一样）。

### 3.4 一个容易想到、但不推荐的折中

「Rust 只做解析和分块，正文还交给 TextKit / TextView 排版」——这其实就是把现在的结构搬到 Rust 里：图片塞进文本系统的问题原样还在；各平台断行结果不同，表格、高度也没法共用。不推荐。

---

## 4. 推荐的结构

```
┌──────────────────────── 各平台外壳（薄）────────────────────────┐
│ macOS   NSView + NSTextInputClient + Core Text 画字形 + NSScrollView │
│ iOS     UIView + UITextInput + UITextInteraction                    │
│ 安卓    自定义 View + InputConnection + Canvas.drawGlyphs           │
│ Windows HWND / WinUI + TSF + DirectWrite                            │
│ 网页    <canvas> + 隐藏输入框（或 Chromium 的 EditContext）         │
└──────────────────────── 同步的进程内调用 ────────────────────────┘
┌──────────────────────────── Rust 核心 ────────────────────────────┐
│ 文档    rope（内部 UTF-8，对外提供 UTF-16 下标）、撤销 / 重做        │
│ 解析    按块增量；保留每个标记的位置；扩展挂点                       │
│ 样式    主题 → 每个节点的样式；「光标附近显示源码」的规则            │
│ 排版    块排版 + parley 段落 + 表格 + RaTeX 公式 + 代码块 + 图片占位 │
│         按块缓存；只排看得见的块                                     │
│ 编辑    光标移动、选区、列表续行、自动配对、表格操作、输入法组字     │
│ 绘制    扁平的绘制命令缓冲区                                         │
│ 无障碍  生成 AccessKit 格式的树                                      │
│ 扩展    注册表（语法 / 样式 / 渲染 / 交互）                          │
└───────────────────────────────────────────────────────────────────┘
```

建议的 crate 划分（名字待定）：

| crate | 内容 |
|---|---|
| `*-doc` | rope、编辑操作、撤销、UTF-8 ↔ UTF-16 换算、文档快照 |
| `*-syntax` | 块解析 + 行内解析，产出保留全部源码位置的语法树；扩展语法挂点 |
| `*-layout` | 块排版树、段落（parley）、表格、公式（ratex-layout）、代码块、图片、缓存与按需排版 |
| `*-edit` | 光标与选区、输入规则、表格结构操作、剪贴板（Markdown / 纯文本 / HTML） |
| `*-paint` | 绘制命令格式（带版本号）与生成 |
| `*-a11y` | 无障碍树 |
| `*-ext-*` | 内置扩展：callout、wiki 链接、高亮、任务列表、指令、anim…… |
| `*-ffi` | C 接口（热路径）+ UniFFI（控制接口） |
| `*-render-png` | tiny-skia 出图，供测试和 MCP 的 `render_*` 工具用 |

### 4.1 关键设计决定

| # | 决定 | 为什么 |
|---|---|---|
| D1 | **文字是唯一真源**。所有编辑最终都是改文字；表格加一列、anim「保存视角」都是对源码的替换 | 和 Obsidian 兼容；撤销、同步、Agent 改写都简单 |
| D2 | **编辑模式**：默认「实时预览」（光标所在的地方显示源码，离开就渲染）；安卓的「所见即所得」= 同一个引擎、标记永远不显示，加一排工具栏命令 | 两种模式只是「隐藏规则」不同，代码全部共用 |
| D3 | 隐藏的标记在排版里**真的不占位置**（折叠区间），光标移动可以选择跳过 | 去掉「缩成小字号」带来的选区、复制、光标问题 |
| D4 | **块是排版的基本单位**：段落、标题、列表项、引用 / callout、代码块、表格、块公式、扩展块各自独立排版、独立缓存（键：内容哈希 + 宽度 + 主题版本 + 是否显示源码）。文档高度 = 各块高度之和；屏幕外的块先估高度，滚到附近再精确排 | 打字只重排一个块；打开大文档只排首屏 |
| D5 | **表格是真正的网格**：每格一个 parley 段落；列宽按「最小内容宽 / 最大内容宽」分配（同 CSS 自动表格算法）；中文断行用 ICU 规则。宽表格的横向滚动由核心处理（块有自己的横向偏移，外壳只转发手势），不用覆盖视图。编辑单元格 = 光标落在这一格对应的源码区间里，走同一条输入法路径，不另开编辑框 | 去掉现在表格的全部特殊处理 |
| D6 | **公式**：RaTeX 进程内排版；KaTeX 字体打包进引擎；`\text{}` 里的中文走同一套字体回退；解析失败时显示源码，并给出 RaTeX 的错误信息 | 不再静默地显示源码，作者知道哪里写错了 |
| D7 | **绘制命令**是扁平、带版本号的缓冲区：字形串（字体 id + 字形 id 数组 + 位置数组 + 颜色）、矩形、圆角矩形、路径、图片（按 id）、裁剪 / 平移 / 横向滚动分组、原生视图占位。字体按 id 登记一次，外壳据此建 `CTFont` / `android.graphics.fonts.Font` / `IDWriteFontFace`。字形交给各平台自己的光栅化去画，观感和系统一致。按块分层，滚动时不重画 | 外壳很薄；各平台画出来一样 |
| D8 | 核心与外壳之间是**同步的进程内调用**，不用异步消息 | xi-editor（Rust 核心 + 原生前端，异步 JSON 通信）的作者在回顾里认为异步多进程结构是主要失误之一 |
| D9 | 跨边界的位置**一律用 UTF-16 下标**（苹果、安卓、Windows 的输入接口都是 UTF-16），核心内部用 UTF-8 字节下标，rope 负责换算 | 输入法接口直接对得上，不会错位 |
| D10 | 每个文档对象只在一个线程上用（通常是界面线程）。整篇首次排版、代码着色、大批公式可以拿文档快照在后台线程算，结果按版本号合并，过期的丢掉 | 界面线程不卡；没有锁 |

### 4.2 绑定方式

- **控制接口**（打开文档、设主题、编辑命令、注册扩展、服务回调）：UniFFI，一次生成 Swift 和 Kotlin 两份。
- **每帧的热路径**（取绘制命令、点击位置换算）：手写 C 接口，传一块内存的指针和长度，外壳直接读，不经过序列化。UniFFI 的 Kotlin 绑定基于 JNA，单次调用比 JNI 慢，所以安卓的绘制路径用手写 JNI + `DirectByteBuffer`。
- **Windows**：App 用 Rust 写就直接调 Rust API；用 C# 就走 C 接口（UniFFI 有第三方 C# 生成器）。
- **打包**：苹果出 XCFramework + Swift Package（照 RaTeX 的做法）；安卓出 AAR（cargo-ndk 编 `arm64-v8a`，和 UniReader 安卓现在只打 arm64 一致）。

---

## 5. 扩展机制（重点）

分四层，越往下越强、也越依赖平台：

| 层 | 能做什么 | 例子 | 写在哪 |
|---|---|---|---|
| L1 语法 | 新的行内定界符、行内指令、块容器、按语言认的围栏块 | `==高亮==`、`@font(size: 18){…}`、`> [!note]`、```anim | Rust |
| L2 样式 | 节点 → 主题里的样式 | 高亮底色、callout 配色 | Rust 或主题配置 |
| L3 渲染 | 给定源码和宽度，返回尺寸和绘制命令；可以响应点击 / 拖动 / 按键；可以要求逐帧刷新 | anim 分步演示、mermaid、图表 | **Rust（推荐，所有平台自动可用）** |
| L4 原生视图 | 核心在版面里留一个矩形，外壳在那里放一个 SwiftUI / Compose / WinUI 视图，核心在滚动和重排时报告它的新位置 | grapher 3D 图（Metal）、视频 | 各平台各写 |

规则（沿用现在引擎里已经证明好用的几条）：

- 内置语法永远先认，扩展不能抢走核心 Markdown 的文字；没注册的写法保持原样文字。
- 注册的扩展集合算进解析缓存的键里，运行时增删扩展会自动让缓存失效。
- **内置功能也按扩展的方式写**（callout、wiki 链接、任务列表、指令……），这样能证明扩展接口够用。
- 块的「查看状态」（anim 播到第几步、grapher 当前视角）**不写回文字**，由核心按块记住；要写回的（「保存视角」）通过引擎的「替换本块源码」接口，走正常的编辑和撤销。

L3 接口草图：

```rust
pub trait BlockRenderer: Send + Sync {
    /// 认哪些围栏语言，例如 ["anim"]
    fn languages(&self) -> &[&str];
    /// 解析源码，得到可缓存的中间结果；写错的行作为诊断信息返回
    fn prepare(&self, source: &str, env: &Env) -> Result<Box<dyn PreparedBlock>, Vec<Diagnostic>>;
}

pub trait PreparedBlock {
    fn measure(&self, width: f32, state: &BlockState) -> Size;
    fn paint(&self, frame: &Frame, state: &BlockState, out: &mut PaintBuilder);
    /// 点击、拖动、按键（坐标已换算到块内）
    fn on_event(&mut self, ev: &BlockEvent, state: &mut BlockState, cx: &mut BlockCx) -> EventResult;
    /// 需要逐帧刷新时返回 true；核心只在有可见块在动时才向外壳要帧
    fn is_animating(&self, state: &BlockState) -> bool;
}
```

动画：核心只在有可见块需要动的时候，才向外壳要帧（`CADisplayLink` / `Choreographer`），而且只重画那一块。

另外两条路：

- **宿主语言实现扩展**：用 UniFFI 让 Swift / Kotlin 实现 `BlockRenderer`。适合只在某个 App 里用、又急着要的东西；代价是每个平台各写一份，每次调用都要跨语言。能用 Rust 写的尽量用 Rust。
- **第三方插件**（WASM 沙箱）：以后需要再说，现在不做。

### 5.1 anim 块的迁移

`Sources/Anim/` 里的解析（`AnimText`）、套件展开（`AnimKits` ~ `AnimKits7`）、执行（`AnimState`）、布局（`AnimLayout`）、绘制（`AnimPainter`）整体搬进一个 Rust 扩展 crate，绘制改为输出绘制命令（语义状态色从主题取）。之后：

- Mac、安卓、Windows、网页用同一份，删掉 Kotlin 那份；
- `anim-vectors` 变成 Rust 单元测试；
- MCP 的 `render_anim` 直接用 `*-render-png` 出图，连服务器上都能跑。

grapher 依赖 GrapherKit（3D、实时旋转），先走 L4 原生视图，静态缩略图可以由宿主提供图片。

---

## 6. 速度：目标和做法

「现在」一栏来自 UniReader 的 `spike/markdown-relayout-cost.swift`；「目标」是要在验证小样里实测确认的数，不是承诺。

| 场景 | 现在 | 目标 | 做法 |
|---|---|---|---|
| 打字 | 7~12ms / 字（17K~52K 字） | 核心 ≤ 2ms，与文档长度无关 | 只重新解析、重排改动所在的块；只重画变了的区域 |
| 打开 52K 字的笔记 | — | 首屏 ≤ 30ms | 只排看得见的块，其余先估高度 |
| 整篇替换（Agent 改写）45K 字 | 390~450ms | ≤ 30ms | 新旧文字比对，只重排变了的块 |
| 拖动改宽度 | 要专门节流 | 每帧只排看得见的块 | parley 宽度变了只重新断行、不重新整形 |
| 大量公式 | PNG 磁盘缓存 | 按（公式, 字号, 显示 / 行内）缓存排版结果 | RaTeX 进程内，没有 JSON 和图片 |

---

## 7. 解析器：自己写

编辑器需要的东西，现成的解析库都不完全满足：每个标记（`**`、`|`、`$`）的精确位置、打字打到一半时的容错、按块增量、扩展语法挂点。

| 库 | 版本 | 优点 | 为什么不直接拿来做编辑器解析 |
|---|---|---|---|
| pulldown-cmark | 0.13.6 | 快；事件流带源码位置；有公式选项 | 没有自定义语法的插件接口 |
| comrak | 1.2.0 | 完整语法树、带源码位置；GFM、wiki 链接、公式选项 | 同上；语法树偏重 |
| markdown（markdown-rs） | 1.0.0 | mdast 语法树、带位置 | 同上；2025-04 后没再更新 |
| tree-sitter-md | 0.5.4 | 真正的增量解析 | 块和行内是两套语法、和 CommonMark 不完全一致；加自定义语法要改语法文件；带 C 代码 |

建议：照现在 Swift 引擎里的 `BlockParser` / `InlineParser` 的设计（先分块、再按优先级认行内，各段互不交叉）用 Rust 重写。用 CommonMark / GFM 官方测试用例，加上与 pulldown-cmark / comrak 的差异对比测试和模糊测试来保证正确。

代码着色同理：只给写明了、且认得的语言着色，**绝不猜语言**（UniReader 实测 highlight.js 猜语言 60 行要 0.35~0.6 秒）。实现可以先放在扩展接口后面，以后再定用 tree-sitter 还是别的。

---

## 8. 各平台外壳要做的事

| 平台 | 视图与绘制 | 输入 | 其他 |
|---|---|---|---|
| macOS | layer-backed `NSView`，按块分层；`CTFontDrawGlyphs` 画字形；接 `NSScrollView` | `NSTextInputClient`（`firstRectForCharacterRange` 定候选框位置） | `NSSpellChecker`、`NSWritingToolsCoordinator`、AccessKit、剪贴板（md / html / rtf）、拖放、右键菜单、`NSTextFinderClient`；SwiftUI 包装 |
| iOS | `UIView` | `UITextInput` + `UITextInteraction`（系统的选区手柄、放大镜） | 无障碍可能要先自己接 `UIAccessibility` |
| 安卓 | 自定义 `View`；`Canvas.drawGlyphs`（API 31+） | `onCreateInputConnection` 返回自己的 `InputConnection`（`setComposingText`、`commitText`、`getTextBeforeCursor`……）；`CursorAnchorInfo` 定候选框位置 | 选区手柄、`Magnifier`、AccessKit 安卓、`Choreographer` |
| Windows | 子窗口或 WinUI `SwapChainPanel`；Direct2D + DirectWrite 画字形 | TSF；或 WinRT 的 `CoreTextEditContext`（桌面 App 能否用要验证） | AccessKit Windows（UI Automation） |
| 网页 | `<canvas>` | 隐藏输入框；Chromium 系浏览器可以用 EditContext | WASM 体积要控制 |

---

## 9. 先做的验证小样

| # | 验证什么 | 通过标准 |
|---|---|---|
| S1 | **苹果字体与画字**：parley + fontique 排一段中英混排（苹方 + SF），用 `CTFontDrawGlyphs` 画；与 `NSTextView` 排同一段文字截图对比；52K 字中文笔记全量排版耗时 | 肉眼看不出差别，字距一致；全量排版明显快于现在 |
| S2 | **Mac 中文输入**：最小的 `NSView` + `NSTextInputClient`：系统拼音、你常用的第三方输入法、日文、emoji 面板、听写；候选框跟着光标；组字下划线 | 行为和「文本编辑」App 一致 |
| S3 | **RaTeX 进程内**：200 条行内 + 50 条块公式的笔记，排版耗时与内存；基线与现在的图片方案对比 | 比现在快，基线正确 |
| S4 | **安卓画字与输入**：cargo-ndk 出 `.so`；Kotlin `View` 读绘制命令后 `drawGlyphs`；`InputConnection` 接 Gboard、搜狗拼音、手写；在小米 Pad 6 上测滚动帧时间 | 输入法组字、删除、选词都正常；滚动不掉帧 |
| S5 | **表格**：20 列中文表的列宽；单元格里光标编辑、Tab 跳格；宽表格横向滚动和惯性 | 不需要任何覆盖视图 |
| S6 | **绑定开销**：UniFFI 控制接口 + 手写 C / JNI 热路径；每帧读 1 万个字形的耗时 | 每帧 < 1ms |

怎么判断：
- S1 不通过 → 苹果平台改用 Core Text 整形（接受各平台断行有细微差别），其余照旧；
- S2 是必须通过的。Zed 等自绘编辑器都做到了，风险在工作量，不在能不能做。

---

## 10. 分阶段

| 阶段 | 做什么 | 换掉什么 |
|---|---|---|
| P0 | 验证小样 S1~S6 | — |
| P1 只读显示（Mac + 安卓） | 核心的解析、排版、绘制；两端只读视图；**anim 搬进 Rust** | UniReader 的 `MarkdownDisplayRenderer`（Agent 面板、气泡、习题）；安卓的 Markwon + `MdRender` + Kotlin 动画引擎 |
| P2 Mac 编辑器 | 实时预览编辑、表格编辑、公式、扩展、Writing Tools、拼写、查找 | 按 App 逐个切：UniReader → Perch → FreeMind。旧引擎保留开关，直到功能对照表（现有 README 列的功能逐条）全部通过 |
| P3 安卓编辑器 | 所见即所得模式 | 安卓的笔记编辑 |
| P4 按需 | iOS、Windows、网页（Jasper） | — |

P1 的好处是没有输入法问题，风险最低，而且一做完两端显示结果就一致了。

---

## 11. 需要你决定的事

1. **Windows 版 App 打算用什么写**（Rust 直接写 / C# + WinUI / 别的）？这决定 Windows 外壳和绑定方式。
2. **安卓最低版本能不能从 26 提到 31**（`Canvas.drawGlyphs` 需要）？
3. **要不要 iOS**？
4. **编辑模式**：Mac 默认「实时预览」，安卓「所见即所得（标记永远不显示）」，这个理解对不对？
5. **仓库与许可证**：开源（MIT / Apache-2.0）还是私有？新引擎从零写，不受 swift-markdown-engine 约束；但如果移植它的代码（比如解析器的写法），要保留它的 Apache-2.0 声明。
6. **SwiftUI 接口要不要沿用** `NativeTextViewWrapper` 的参数形状，方便三个 App 切换？建议做一个形状相近的包装，但不追求完全兼容。

---

## 参考来源

- [parley（crates.io / docs.rs）](https://docs.rs/crate/parley/latest)、[linebender/parley](https://github.com/linebender/parley)
- [fontique 各平台后端源码](https://docs.rs/crate/fontique/0.9.0/source/src/backend/mod.rs)
- [harfrust README（性能与一致性说明）](https://docs.rs/crate/harfrust/0.9.0)
- [UniFFI CHANGELOG](https://github.com/mozilla/uniffi-rs/blob/main/CHANGELOG.md)、[UniFFI 外部语言实现 trait](https://mozilla.github.io/uniffi-rs/foreign_traits.html)
- [Swift 6.3 带来官方安卓 SDK](https://alternativeto.net/news/2026/3/swift-6-3-introduces-the-first-official-android-sdk-and-improved-c-interoperability)、[Swift SDK for Android 公告](https://swift.org/blog/nightly-swift-sdk-for-android/)
- [accesskit_android](https://docs.rs/crate/accesskit_android/0.7.2/source/README.md)、[AccessKit iOS（NLnet）](https://nlnet.nl/project/AccessKit-iOS/)
- [NSWritingToolsCoordinator](https://developer.apple.com/documentation/appkit/nswritingtoolscoordinator.md)、[为自定义文本引擎接入 Writing Tools](https://developer.apple.com/documentation/appkit/enhancing-your-custom-text-engine-with-writing-tools.md)、[论坛：替换走 insertText 的问题](https://developer.apple.com/forums/thread/821703)、[NSTextInputClient](https://developer.apple.com/documentation/appkit/nstextinputclient.md)
- [Android TextShaper / drawGlyphs](https://developer.android.com/reference/kotlin/android/text/TextShaper)、[PositionedGlyphs](https://developer.android.com/reference/kotlin/android/graphics/text/PositionedGlyphs)
- [Windows 自定义文本输入（CoreTextEditContext）](https://learn.microsoft.com/en-us/windows/apps/develop/input/custom-text-input)
- [pulldown-cmark](https://cdn.jsdelivr.net/gh/pulldown-cmark/pulldown-cmark@main/README.md)、[comrak](https://docs.rs/crate/comrak/0.58.0)
- [writ（基于 parley 的 Markdown 编辑器）](https://lib.rs/crates/writ)
- [xi-editor 回顾](https://raphlinus.github.io/xi/2020/06/27/xi-retrospective.html)
- 本地：`RaTeX/`（`crates/ratex-types/src/display_item.rs`、`docs/DISPLAYLIST_JSON_PROTOCOL.md`）、`swift-markdown-engine/ARCHITECTURE.md`、`uni-reader/project.yml`、`uni-reader/docs/agents/PITFALLS.md`、`uni-reader/docs/ANIM-BLOCK-PLAN.md`
