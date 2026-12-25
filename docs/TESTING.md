# 测试

```bash
scripts/test.sh      # 在 Mac 上跑全部：引擎单元测试 + 编辑场景（引擎层） + 同一批场景走真实按键路径
```

## 编辑场景：`tests/editing/*.cases`

一个场景 = 编辑前的文字（含光标）→ 按的键 → 期望的文字（含光标）。同一批文件跑两遍：

| 跑法 | 命令 | 走的路径 |
|---|---|---|
| 引擎层 | `cargo test -p markdown-engine-native --test editing -- --nocapture` | 直接调用引擎的编辑接口，快 |
| 真实按键路径 | `MdDemo --cases tests/editing` | 合成的 NSEvent 送进编辑器视图：keyDown → 输入法 / 按键绑定 → doCommand / insertText → 引擎；组字步骤调用 `NSTextInputClient` 的方法 |

列表回车那次的问题就是只在第二种跑法里才会出现（单元测试直接调引擎全过，真实按键走了另一条路）。

### 写法

```text
=== 有子列表的项末尾回车：新的同级项，子列表归新项
ref: 原引擎 / Obsidian 都在光标处插入（用户截图 1）
before:
1. a
2. b‸
   - c
keys: <Enter>x
after:
1. a
2. b
3. x‸
   - c
```

- `‸` 光标，`⟦…⟧` 选区（光标在 `⟧` 一侧）。
- 文字块到下一条指令为止；末尾空行会去掉，最后一行写 `⏎` 表示文字以换行结尾。
- `options: auto_pair=off reveal=off`：关掉自动补全括号 / 光标处显示标记。
  `images=200x100`：假装 App 已经读到每张图片、原始大小 200×100；`images=missing`：每张都读不到；不写就一直是「还没读到」（显示说明文字）。
  `custom=anim:80`：把围栏语言 `anim` 注册成自定义块，假装 App 量出来的高度都是 80。
  `fold=all` / `fold=2`：按键之前折叠全部标题 / 目录里的第 2 个标题。`cjk=on`：打开中英文自动间距。
  `cards=320`：编辑区宽 320，窄屏的宽表格显示成卡片；引擎层每一步都检查表格没有变成横向滚动。
- `ref:` 写这个期望依据什么（Obsidian、原 swift-markdown-engine 的哪个测试、用户截图）；和参照不一样的地方写明原因。
- 按键：`<Enter> <S-Enter> <Tab> <S-Tab> <BS> <Del> <M-BS> <Left> <Right> <Up> <Down> <Home> <End> <M-Left> <M-Right> <DocStart> <DocEnd>`
  （前面加 `S-` 是按住 Shift 扩展选区），`<Marked:…>` 输入法组字、`<Commit:…>` 上屏、`<Paste:…>` 粘贴（`\n` 是换行），
  `<Undo> <Redo> <SelectAll>`，`<TableOp:N>` 表格操作（N 是 `MD_TABLE_*` 的值，如 11 上移行）；其他字符逐个当作打字（`\<` 打出 `<`）。

### 每一步自动检查的（引擎层）

除了比较最终结果，每按一个键都检查：

1. 光标停在允许停的位置（不在藏起来的前缀、表格竖线、段落之间那一行分隔空行里；回车刚留下、光标还在旁边的那一行空行除外）；
2. 光标有屏幕位置，高度看得见；
3. **光标不压在它不属于的段落上**（光标飘在两行之间的间隙里就是这个，用户截图 4 那次）；

结束后再检查：

4. 撤销到底等于编辑前，重做到底等于结果；
5. 把结果当新文档从头排版，光标位置和文档高度与一路编辑过来的一致（查缓存错误）；
6. 从文档开头一格一格右移到结尾，每个位置都满足 1~3。

真实按键路径检查结果、每一步光标有屏幕位置、撤销到底等于编辑前。

### 约定

- 用户报的编辑问题，先写成场景（期望按 Obsidian / 原引擎），确认它失败，再改代码。
- 期望不要照着当前实现抄；拿不准的写进 `ref:`，并问用户。

## 不许出错退出

引擎里的错误（panic）跨过 C 接口会让宿主 App 整个退出，所以另有两项专门找这类问题（`scripts/test.sh` 里都会跑）：

- `tests/robustness.rs`：把 Markdown 记号和汉字、全角标点、emoji 随机拼成 1.2 万段文字，逐段解析、排版、编辑。
- `tests/corpus.rs`：拿真实文档回放：整篇排版、按前缀一段段喂（流式回复）、几处编辑后撤销。默认用仓库自己的文档；
  宿主可以用 `MD_CORPUS=<文件>` 指定自己的文档（多段文字用 U+001E 分隔）。

即使还有漏网的错误，每个 C 接口入口也会接住它并返回默认值；解析出错时整篇按纯文字显示，某一块排版出错时只有这一块按纯文字显示。

## iOS / iPadOS

`scripts/test-ios.sh`，在 Mac 上跑，不需要设备和模拟器：检查真机和模拟器版编得过、链接得上，再把同一份 UIKit 代码编成 Mac Catalyst 版，在后台跑 `demo/ios/Sources/SelfTest.swift`（高度、分块绘制和直接绘制逐像素比较、系统选字接口、点按、宽表格、深浅色、自动行高、旁白），以及同一批 `tests/editing/*.cases` 编辑场景（经过系统键盘用的 `UITextInput` 接口）和输入法、系统光标、键盘遮挡、粘贴、系统查找会话、拼写、拖放等检查（`EditorTest.swift`）。报告和截图在 `demo/ios/build/selftest/`。`--quick` 只跑自测；`--device` 在接着的 iPhone / iPad 上跑同一份自测（动设备前先问用户）；`--touch` 用真实触摸和系统键盘测（`demo/ios/UITests`，约 3 分钟，手机要用数据线接着、解锁、装了拼音键盘；走 Wi-Fi 时测试程序一启动就会断开），可以在后面写一个测试名只跑那一项。改了选字、光标、键盘、手势，要跑 `--touch`。

Catalyst 用的是 Mac 的字体，证明不了 iPhone 上的字体、触摸手感和系统选字手柄，这些要在真机上看。

## 其他

- 单元测试：`cargo test -p markdown-engine-native --lib`（解析、映射、编辑命令的细节）。
- 离屏出图：`MdDemo --snapshot out.png [--find 文字 --around-caret]`、`MdDemo --compare out.png`（和原生 Core Text 对比）。
- 单条按键脚本：`MdDemo --keytest "find:…|key:return|type:…" --out 图.png`，打印光标附近的源码。
- 输入日志：创建 `~/Library/Logs/MarkdownEngineNative-input.log` 后，用到这个包的 App 都会记录每次按键走的路径。
- 包的宿主接口：`MdDemo --api-test`，逐条检查设正文、替换、按键拦截、菜单加工、`[[…]]` 解析、页边、只读视图、自定义块写回（`scripts/test.sh` 的最后一步）。
