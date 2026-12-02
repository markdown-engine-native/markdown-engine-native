# markdown-engine-native

从零写的 Markdown 编辑与显示引擎。写的时候就是排好版的样子，光标移到哪里，哪里才露出 Markdown 标记，
和 Typora、Obsidian 的实时预览一样。目标是同一个核心用在 macOS、安卓和 Windows 上。

![预览](docs/images/preview.png)

## 特点

- **边写边看**：光标所在的地方显示 `**`、`#` 这些标记，光标离开就恢复成排好版的样子；文件始终是普通的 Markdown 文字。
- **中英文混排**：中英文之间的间距、标点挤压、避头尾，中文长句在表格里也能正常换行。
- **公式**：行内公式和块公式，和文字对齐；写错时直接显示哪里错了。
- **表格**：真正的表格，可以直接在格子里编辑，增删行列、改对齐方式。
- **列表和任务**：回车自动续号，Tab 缩进，勾选框可以点。
- **引用、提示框、双链**：支持 Obsidian 风格的提示框（callout）和 `[[笔记]]`。
- **图片**：本地图片和网络图片，可以指定显示大小。
- **日常编辑**：查找替换、撤销重做、拼写检查、中文输入法、深色模式。

![编辑时只在光标处显示标记](docs/images/editing.png)

![深色模式](docs/images/dark.png)

## 现状

早期版本。现在有一个 macOS 演示程序，可以打开、编辑、保存 Markdown 文件；安卓和 Windows 还没有开始。

## 试用

需要 macOS 15 以上、Xcode 和 Rust，从源码编译，步骤见 [DEV.md](DEV.md)。

## 许可证

[MIT](LICENSE-MIT) 或 [Apache-2.0](LICENSE-APACHE)，任选其一。
