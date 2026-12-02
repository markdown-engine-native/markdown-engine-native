# 脚注、引用式链接和 HTML

## 脚注

RaTeX 是用 Rust 写的公式排版库[^ratex]，parley 负责文字排版[^2]。脚注编号可以是数字，也可以是名字。

没有定义的 [^missing] 和正则表达式 [^0-9] 保持原样。

## 引用式链接

参考 [Rust 官网][rust]、[parley][] 和 [CommonMark]。没有定义的 [方括号] 就是普通文字。

## 行内 HTML

<u>下划线</u>、<mark>标记</mark>、<kbd>⌘</kbd> + <kbd>C</kbd>、H<sub>2</sub>O、E = mc<sup>2</sup>、<span style="color: #E8590C">橙色文字</span>、<a href="https://example.com">HTML 链接</a>。<!-- 这段注释不显示 -->

表格里换行：

| 名称 | 说明 |
|---|---|
| 两行 | 第一行<br>第二行 |
| 图标 | <img src="images/badge.png" width="24"> 小图 |

## 整段 HTML

<details>
<summary>点击展开的内容</summary>

折叠块里的 **Markdown** 照常显示。

</details>

<div align="center">
  <img src="images/dusk.png" width="240" alt="黄昏">
  <p>图片下面的说明文字，<b>加粗</b>和 <i>斜体</i>。</p>
</div>

<table>
  <tr><th>语言</th><th>用途</th></tr>
  <tr><td>Rust</td><td>引擎</td></tr>
  <tr><td>Swift</td><td>macOS 外壳</td></tr>
</table>

<!-- 整段注释：阅读时不显示 -->

[^ratex]: RaTeX 在进程内排版公式，不需要网页视图。
    第二行缩进四格，仍然属于这个脚注。
[^2]: 见 [parley][] 的文档。

[rust]: https://www.rust-lang.org "Rust"
[parley]: https://github.com/linebender/parley
[commonmark]: https://commonmark.org
