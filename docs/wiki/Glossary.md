# Glossary

The full, maintained list is
[`GLOSSARY.md`](https://github.com/JoeyHammoth/project-umbra/blob/main/GLOSSARY.md)
in the repository; it is the one to cite. The terms below are the ones the app and
the FAQ use most.

| Term | Meaning |
|---|---|
| **Opacity** | `X = Lρ`: density integrated along a line of sight, in g cm⁻². What muography measures. |
| **Ray cell** | One (detector, angular bin) pair — a single row of `L`. |
| **Path-length operator** | The sparse CSR matrix of path lengths through voxels. Its adjoint is back projection. |
| **Back projection** | `Lᵀ`: smearing ray values across the voxels they cross. Used to reconstruct *and* to scan. |
| **Fidelity level** | L0 Beer–Lambert, L1 Gaisser + CSDA (default), L2 adds multiple scattering and background. |
| **CSDA** | Continuous slowing-down: `E_min(X) = (a/b)(e^{bX} − 1)`. |
| **Void template** | The analytic primitive hypothesised at a candidate centre and scale during a scan. |
| **Test statistic (TS)** | Twice the log-likelihood ratio between a hypothesised void and the reference structure. |
| **Local significance** | `Z = U/√I` for one candidate, uncorrected for scanning many candidates. |
| **Look-elsewhere effect** | The inflation of false positives when many positions are tested; corrected by Monte Carlo nulls plus Euler-characteristic extrapolation. |
| **Asimov dataset** | The dataset where observed equals expected under the alternative; gives the median expected significance `Z_A`. |
| **Nuisance parameter** | Density scale, flux normalisation, efficiency, alignment — profiled out, never ignored. |
| **Missing wedge** | Directions no detector sees through a voxel; why limited-angle reconstructions elongate. |
| **PSF** | Point-spread function: how a point of density is blurred by geometry and prior. |
| **Reference structure** | The known stone geometry `ρ_ref`. Voids only remove material, hence the one-sided prior. |
| **Exposure** | Observation time `T`; expected counts scale linearly with it. |
| **Coupled Poisson** | Counts at any exposure from binomial thinning between log-spaced checkpoints, so scrubbing is monotone. |
| **ComputeBus** | The in-browser task graph: content keys, priorities, cancellation, progressive results. |
| **Laplace σ** | The error bar from the curvature of the likelihood at the fit: local, Gaussian and cheap. |
| **Sampled σ** | The error bar from a posterior sample: the same quantity done the expensive way. |
