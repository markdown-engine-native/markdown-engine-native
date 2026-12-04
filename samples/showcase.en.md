# Equations of Physics

This sample shows how the engine lays out text: **bold**, *italic*, ~~strikethrough~~, ==highlight==, `inline code`, a [link](https://en.wikipedia.org/wiki/Maxwell%27s_equations) and a [[wiki link]]. Formulas sit in the same layout as the words: mass–energy equivalence $E = mc^2$, the de Broglie wavelength $\lambda = h/p$, the uncertainty principle $\Delta x \, \Delta p \ge \hbar/2$, and Boltzmann's entropy $S = k_B \ln \Omega$.

## Maxwell's equations

$$
\begin{aligned}
\nabla \cdot \mathbf{E} &= \frac{\rho}{\varepsilon_0} & \nabla \cdot \mathbf{B} &= 0 \\
\nabla \times \mathbf{E} &= -\frac{\partial \mathbf{B}}{\partial t} & \nabla \times \mathbf{B} &= \mu_0 \mathbf{J} + \mu_0 \varepsilon_0 \frac{\partial \mathbf{E}}{\partial t}
\end{aligned}
$$

## The Schrödinger equation

$$
i\hbar \frac{\partial}{\partial t} \Psi(\mathbf{r}, t) = \left[ -\frac{\hbar^2}{2m} \nabla^2 + V(\mathbf{r}, t) \right] \Psi(\mathbf{r}, t)
$$

## Einstein's field equations

$$
R_{\mu\nu} - \frac{1}{2} R \, g_{\mu\nu} + \Lambda g_{\mu\nu} = \frac{8 \pi G}{c^4} T_{\mu\nu}
$$

## The Dirac equation and QED

$$
\left( i \hbar \gamma^\mu \partial_\mu - m c \right) \psi = 0
\qquad
\mathcal{L}_{\text{QED}} = -\frac{1}{4} F_{\mu\nu} F^{\mu\nu} + \bar{\psi} \left( i \gamma^\mu D_\mu - m \right) \psi
$$

## Physical constants

| Constant | Symbol | Value | Unit |
|:---|:---:|---:|:---|
| Speed of light in vacuum | $c$ | 299 792 458 | m/s |
| Planck constant | $h$ | 6.626 070 15 × 10⁻³⁴ | J·s |
| Gravitational constant | $G$ | 6.674 30 × 10⁻¹¹ | m³/(kg·s²) |
| Boltzmann constant | $k_B$ | 1.380 649 × 10⁻²³ | J/K |
| Elementary charge | $e$ | 1.602 176 634 × 10⁻¹⁹ | C |

## Study plan

- [x] Derive the wave equation for light from Maxwell's equations
- [x] Solve the Schrödinger equation for hydrogen: $E_n = -13.6\,\text{eV}/n^2$
- [ ] Understand the geodesic equation of general relativity
  - Christoffel symbols
  - The Riemann curvature tensor

> [!tip] Tip
> The speed of light $c = 1/\sqrt{\mu_0 \varepsilon_0}$ follows directly from Maxwell's equations[^1].

```python
# Energy levels of hydrogen, in electronvolts
def energy_level(n: int) -> float:
    return -13.6 / n ** 2

print([round(energy_level(n), 2) for n in range(1, 5)])
```

[^1]: Maxwell found in 1865, in *A Dynamical Theory of the Electromagnetic Field*, that electromagnetic waves travel at the speed of light.
