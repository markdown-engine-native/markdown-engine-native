# 物理学里的方程

这份样张展示引擎的排版：**中英文混排**、*斜体*、~~删除线~~、==高亮==、`行内代码`、[链接](https://zh.wikipedia.org/wiki/麦克斯韦方程组) 和 [[双链]]。公式和正文在同一套排版里：质能方程 $E = mc^2$，德布罗意波长 $\lambda = h/p$，不确定性原理 $\Delta x \, \Delta p \ge \hbar/2$，玻尔兹曼熵 $S = k_B \ln \Omega$。

## 麦克斯韦方程组

$$
\begin{aligned}
\nabla \cdot \mathbf{E} &= \frac{\rho}{\varepsilon_0} & \nabla \cdot \mathbf{B} &= 0 \\
\nabla \times \mathbf{E} &= -\frac{\partial \mathbf{B}}{\partial t} & \nabla \times \mathbf{B} &= \mu_0 \mathbf{J} + \mu_0 \varepsilon_0 \frac{\partial \mathbf{E}}{\partial t}
\end{aligned}
$$

## 薛定谔方程

$$
i\hbar \frac{\partial}{\partial t} \Psi(\mathbf{r}, t) = \left[ -\frac{\hbar^2}{2m} \nabla^2 + V(\mathbf{r}, t) \right] \Psi(\mathbf{r}, t)
$$

## 爱因斯坦场方程

$$
R_{\mu\nu} - \frac{1}{2} R \, g_{\mu\nu} + \Lambda g_{\mu\nu} = \frac{8 \pi G}{c^4} T_{\mu\nu}
$$

## 狄拉克方程与量子电动力学

$$
\left( i \hbar \gamma^\mu \partial_\mu - m c \right) \psi = 0
\qquad
\mathcal{L}_{\text{QED}} = -\frac{1}{4} F_{\mu\nu} F^{\mu\nu} + \bar{\psi} \left( i \gamma^\mu D_\mu - m \right) \psi
$$

## 物理常数

| 常数 | 符号 | 数值 | 单位 |
|:---|:---:|---:|:---|
| 真空中的光速 | $c$ | 299 792 458 | m/s |
| 普朗克常数 | $h$ | 6.626 070 15 × 10⁻³⁴ | J·s |
| 万有引力常数 | $G$ | 6.674 30 × 10⁻¹¹ | m³/(kg·s²) |
| 玻尔兹曼常数 | $k_B$ | 1.380 649 × 10⁻²³ | J/K |
| 元电荷 | $e$ | 1.602 176 634 × 10⁻¹⁹ | C |

## 学习计划

- [x] 从麦克斯韦方程组推出电磁波的波动方程
- [x] 解氢原子的薛定谔方程，得到能级 $E_n = -13.6\,\text{eV}/n^2$
- [ ] 理解广义相对论里的测地线方程
  - 克里斯托费尔符号
  - 黎曼曲率张量

> [!tip] 提示
> 真空中的光速 $c = 1/\sqrt{\mu_0 \varepsilon_0}$ 可以直接从麦克斯韦方程组得到[^1]。

```python
# 氢原子的能级（电子伏特）
def energy_level(n: int) -> float:
    return -13.6 / n ** 2

print([round(energy_level(n), 2) for n in range(1, 5)])
```

[^1]: 麦克斯韦在 1865 年的论文《电磁场的动力学理论》里算出电磁波的速度和光速相同。
