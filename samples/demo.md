# Markdown 引擎验证样张

这一页用来检查新引擎的排版：**中英文混排**、*斜体*、~~删除线~~、==高亮==、`行内代码`、[链接](https://example.com) 和 [[双链笔记|双链]]。The quick brown fox jumps over the lazy dog — 英文与中文之间的间距、标点挤压、行高都在这里看。

行内公式和正文在同一套排版里：质能方程 $E = mc^2$，求根公式 $x = \frac{-b \pm \sqrt{b^2-4ac}}{2a}$，极限 $\lim_{n\to\infty}\left(1+\frac{1}{n}\right)^n = e$，绝对值 $|A|$ 与范数 $\lVert v \rVert$，带撇号的 $y'$，以及下标里的中文 $[X]_{补}$。公式的基线应当和文字对齐，高的公式会把这一行撑开，而不是压到上下行。

## 块公式

$$
\int_{-\infty}^{+\infty} e^{-x^2}\,dx = \sqrt{\pi}
$$

$$
f(x) = \begin{cases} x^2, & x \ge 0 \\ -x, & x < 0 \end{cases}
\qquad
A = \begin{pmatrix} 1 & 2 & 3 \\ 4 & 5 & 6 \end{pmatrix}
$$

$$
\begin{aligned}
\sin x &= x - \frac{x^3}{3!} + \cdots & \cos x &= 1 - \frac{x^2}{2!} + \cdots \\[6pt]
e^x &= 1 + x + \frac{x^2}{2!} + \cdots & \ln(1+x) &= x - \frac{x^2}{2} + \cdots
\end{aligned}
$$

$$
a \xlongequal{\text{定义}} b, \qquad \boxed{F = ma}, \qquad \underbrace{1 + 2 + \cdots + n}_{n\text{ 项}} = \frac{n(n+1)}{2}, \qquad \ce{2H2 + O2 -> 2H2O}
$$

写错的公式会显示源码和 RaTeX 的报错，而不是静默失败：

$$
\frac{1}{\undefinedcommand}
$$

## 表格

| 方案 | 窗口大小 | 丢包后的处理 | 复杂度 |
|:---|:---:|---|---:|
| 停止等待 | $1$ | 超时重发这一帧 | 低 |
| 回退 N 步（GBN） | $2^n - 1$ | 从丢失的那一帧起**全部重发** | 中 |
| 选择重传（SR） | $2^{n-1}$ | 只重发丢失的帧，接收方要缓存乱序到达的帧 | 高 |
| 绝对值放在表格里 | $|A| = \det A$ | 公式里的竖线不拆格 | — |

中文长句在表格里按版面宽度折行，不需要横向滚动：

| 名称 | 说明 |
|---|---|
| 实时预览 | 光标所在的地方显示 Markdown 源码，光标离开就恢复渲染效果；文字始终是唯一的真实数据，渲染只是它的一种显示方式。 |
| 所见即所得 | 标记永远不显示，用工具栏命令改格式；和实时预览共用同一个引擎，只是隐藏规则不同。 |

## 列表

1. 解析：按块增量，保留每个标记的位置
2. 排版：parley 负责段落，RaTeX 负责公式
   - 表格是真正的网格，列宽按内容分配
   - 宽度变化只重新断行，不重新整形
     - 第三层列表用方块标记
3. 绘制：输出扁平的绘制命令，由各平台原生绘制

- [x] 中英文混排
- [x] 行内公式与块公式
- [ ] 中文输入法（第二步）
- [ ] 选区与光标

## 引用与 Callout

> 文字是唯一真源；渲染只是文字的一种显示方式。
> 引用里的文字用次要颜色显示。

> [!note] 说明
> 这是一个 Obsidian 风格的 callout，里面可以放公式 $\sum_{i=1}^{n} i^2$ 和**格式**。

> [!warning]
> 没有写标题时显示类型名。

> [!tip] 嵌套内容
> - 列表也可以放在 callout 里
> - 第二项

## 图片

单独一行的图片按原始大小显示，比正文宽时缩到正文宽度，比例不变（这张原图 1200×600）：

![黄昏的山](images/dusk.png)

图片也可以夹在文字里 ![徽标|22](images/badge.png) 和文字排在同一行；`|宽度` 或 Obsidian 的 ![[images/badge.png|48]] 写法指定大小。读不到的图片显示说明文字：![找不到的图](images/none.png)。

## 自定义块

App 可以注册自己的围栏语言，块里的内容由 App 自己画，引擎负责留位置、跟着滚动和重排。下面的 `swatch` 是演示用的：每行一个颜色。

```swatch
#E8590C 橙
#2F9E44 绿
#1971C2 蓝
```

## 代码块

```rust
fn main() {
    let greeting = "你好，世界";
    println!("{greeting} — hello, world");
}
```

---

最后一段：标点挤压与避头尾，例如「引号」、（括号）、句号。逗号，问号？感叹号！都不应该出现在行首。A long English sentence that wraps across several lines to check the line height and the paragraph spacing compared with the Chinese paragraphs above.
