# Physics Model

The chain that turns a density field into a count:

```text
ρ → X = Lρ (g cm⁻²) → E_min(X) = (a/b)(e^{bX} − 1)
  → Φ(>E_min, θ) → λ_i = T ε A cosθ ΔΩ Φ + b_i → y_i ~ Poisson(λ_i)
```

A cavity lowers `X`, lowers `E_min`, raises `Φ`, raises the counts. That sign chain
is the whole experiment, and it is why the app can show a picture at all.

**Canonical document:**
[`docs/PHYSICS.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/docs/PHYSICS.md)
— constants, tables, derivatives, and the approximations with their measured
cost. This page is the summary.

## Constants (standard rock)

| Symbol | Value | Meaning |
|---|---|---|
| a | 2.0×10⁻³ GeV cm² g⁻¹ | ionisation term |
| b | 4.0×10⁻⁶ cm² g⁻¹ | radiative term |
| a/b | 500 GeV | critical energy |
| ρ | 2.65 g cm⁻³ | bulk density |
| X₀ | 26.5 g cm⁻² | radiation length |

## Fidelity levels

| Level | Physics | Purpose |
|---|---|---|
| **L0** | Beer–Lambert toy: `λ = K Φ₀ e^{−X/Λ} + b` | Classical transmission tomography applies exactly; fastest baseline |
| **L1** | Gaisser flux + CSDA range–energy | Default; reproduces the ~1% transmission regime |
| **L2** | L1 + Highland multiple scattering + angular resolution + soft background | Realistic degradation; small voids get genuinely hard |

## Exact derivatives

```text
∂Φ(>E,θ)/∂E = −I(E,θ)
dE_min/dX   = a e^{bX}
∂λ/∂X      = −K I(E_min,θ) a e^{bX}
```

No finite differences anywhere: every gradient-based solver runs on these.

## Documented approximations

1. 2-D slice mode treats rays as in-plane (a prism); out-of-plane integration is
   omitted.
2. Point or small detectors; area enters through `K_i`, with optional jittered
   sub-rays.
3. CSDA without range straggling at L0/L1; stochastic losses only in the event
   Monte Carlo.
4. Homogeneous stone with optional layers; real inhomogeneity is a nuisance
   parameter.
5. Schematic geometry for historical monuments — never a prediction about a real
   structure.
