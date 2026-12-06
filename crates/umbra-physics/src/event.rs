//! Event-level muon Monte Carlo (algorithm A12).
//!
//! The forward model says a ray cell sees `λ_i = T k_i Φ(>E_min(X_i))` counts.
//! That is a statement about the *shape* of an arrival distribution: muons cross
//! the acceptance with an energy drawn from the flux, and one is counted when its
//! energy clears the opacity it has to cross. This module samples that process
//! track by track, so `λ` can be checked against events rather than against
//! itself.
//!
//! # What one event is
//!
//! 1. Pick a ray cell with probability proportional to `k_i · Φ(>E_cut, θ_i)` —
//!    how often the sky sends a muon *above the cut* through that cell's
//!    acceptance. Picking by `k_i` alone would be wrong: each cell's spectrum is
//!    normalised by its own cut flux, so the zenith would leak into the shape.
//! 2. Draw `E` from `I(E, θ) = −∂Φ/∂E` for that cell's zenith, between an energy
//!    cut and the top of the flux table. The cut defaults to the table's own
//!    floor: a higher one would let a thin cell (one that clips a corner of the
//!    grid) keep every event, because its `E_min` would lie below the cut, and
//!    that cell would then be over-represented against `λ`.
//! 3. Look up the opacity `X_i` of the cell and keep the event iff
//!    `E > E_min(X_i)`.
//!
//! The survivors of cell `i` are then `Binomial(n_i, p_i)` with
//! `p_i = Φ(>E_min(X_i)) / Φ(>E_cut)`, so their expectation is proportional to
//! `k_i p_i ∝ λ_i`. The *absolute* rate is set by the flux normalisation, which
//! this sampler uses only as a weight; the comparison with `λ` is therefore about
//! the distribution of survivors across cells, with the total matched. That is
//! the part an event generator can get wrong while the closed-form forward model
//! stays right.
//!
//! # Determinism
//!
//! Every event draws from its own stream, keyed by `(scene key, event index)`, so
//! the same seed and scene produce the same tracks regardless of how the work was
//! scheduled — the same counter-based contract the exposure simulator follows.

use umbra_core::{stream_id, Philox};

use crate::constants::{STANDARD_ROCK_A, STANDARD_ROCK_B};
use crate::flux::FluxTable;
use crate::range::e_min;

/// Task id mixed into stream ids for event draws.
const TASK_EVENT: u32 = 3;

/// Grid points in the per-cell energy table.
///
/// Five hundred and twelve log-spaced nodes put `8e-3` of a decade between
/// neighbours. That is fine enough that interpolating `Φ(>E)` between them
/// reproduces the transmission ratio closely — a ninety-six-node table was 5% off
/// at 3 GeV, which a million-event χ² sees immediately — while leaving the
/// per-event inversion a binary search over a flat array rather than a flux
/// lookup per bisection step.
const ENERGY_NODES: usize = 512;

/// Values per track in [`Tracks::data`]: `det`, origin `x y z`, direction
/// `x y z`, energy in GeV, opacity in g cm⁻².
///
/// The detector index is a `u16` stored as `f32`; it is exact in that range and
/// keeps the whole buffer a single `Float32Array` the renderer can upload as one
/// instanced attribute.
pub const TRACK_STRIDE: usize = 9;

/// One ray cell an event can arrive in.
///
/// Mirrors `umbra_forward::RayCell` plus the detector's pose, without this crate
/// depending on the forward model: the sampler needs to know where a track starts
/// and which way it goes, and nothing about voxels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayBin {
    /// Index of the detector the cell belongs to.
    pub det: u16,
    /// Plate centre, in metres.
    pub origin: [f32; 3],
    /// Unit direction the cell looks along.
    pub direction: [f32; 3],
    /// `ε A cos θ ΔΩ` in cm² sr; only ratios matter for event selection.
    pub k_scale: f32,
}

/// How many events to draw, and the physics they are drawn under.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EventConfig {
    /// Events to generate (not survivors: survival is the outcome being sampled).
    pub events: usize,
    /// Stream seed; the same seed and scene reproduce the same tracks.
    pub seed: u64,
    /// Scene identity, mixed into every event's stream id.
    pub scene_key: u64,
    /// Lower edge of the sampled spectrum, in GeV.
    pub e_cut_gev: f32,
    /// CSDA ionisation term `a`, in GeV cm² g⁻¹.
    pub range_a: f32,
    /// CSDA radiative term `b`, in cm² g⁻¹.
    pub range_b: f32,
}

impl Default for EventConfig {
    fn default() -> Self {
        Self {
            events: 65_536,
            seed: 0,
            scene_key: 0,
            // The table's own floor. A cut anywhere above it would let a cell
            // whose `E_min` sits below the cut keep every event it draws, which
            // overstates that cell's share of survivors against `λ`: at 1 GeV a
            // ray that clips a corner of the grid does exactly that.
            e_cut_gev: 0.1,
            range_a: STANDARD_ROCK_A,
            range_b: STANDARD_ROCK_B,
        }
    }
}

/// One surviving muon, as the renderer and the test both read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    /// Detector the muon was counted in.
    pub det: u16,
    /// Where it was counted, in metres.
    pub origin: [f32; 3],
    /// Direction it travelled, unit length.
    pub direction: [f32; 3],
    /// Its energy at the detector, in GeV.
    pub energy_gev: f32,
    /// Opacity it crossed to get there, in g cm⁻².
    pub opacity_gcm2: f32,
}

/// Packed survivors plus the per-cell counts they came from.
///
/// The tracks live in one flat `Vec<f32>` so the whole buffer can be transferred
/// to a worker's caller in one move and uploaded to the GPU as one attribute
/// array. `counts` is the summary the χ² test compares with `λ`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tracks {
    data: Vec<f32>,
    counts: Vec<u32>,
    generated: u32,
}

impl Tracks {
    /// Survivors, one per track.
    pub fn len(&self) -> usize {
        self.data.len() / TRACK_STRIDE
    }

    /// Whether nothing survived.
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// The packed buffer: `TRACK_STRIDE` values per track.
    pub fn data(&self) -> &[f32] {
        &self.data
    }

    /// Survivors per ray cell, in the order the bins were given.
    pub fn counts(&self) -> &[u32] {
        &self.counts
    }

    /// Events drawn, before survival.
    pub fn generated(&self) -> u32 {
        self.generated
    }

    /// Reads one track out of the packed buffer.
    pub fn track(&self, index: usize) -> Option<Track> {
        let start = index.checked_mul(TRACK_STRIDE)?;
        let values = self.data.get(start..start + TRACK_STRIDE)?;
        Some(Track {
            det: values[0] as u16,
            origin: [values[1], values[2], values[3]],
            direction: [values[4], values[5], values[6]],
            energy_gev: values[7],
            opacity_gcm2: values[8],
        })
    }

    /// The buffer and the counts, for a boundary that transfers both.
    pub fn to_arrays(self) -> (Vec<f32>, Vec<u32>) {
        (self.data, self.counts)
    }
}

/// The energy distribution of the muons that enter each cell.
///
/// Built once for the whole run: the flux depends on the zenith but not on the
/// event, so recomputing it per track would multiply the flux lookups by the
/// event count for exactly the same numbers.
///
/// The table holds `Φ(>E)` itself, not the tabulated differential spectrum:
/// `Φ` is the column `λ` is computed from, so the survival probabilities this
/// sampler produces are the ratios the forward model claims rather than a
/// second, independently interpolated approximation of them.
struct EnergyFlux {
    /// `bins * ENERGY_NODES`: `Φ(>E_k, θ_bin)`, descending along each row.
    phi: Vec<f32>,
    /// `log10(e_cut)`: the lowest energy the sampler may draw.
    log_lo: f32,
    /// Node spacing in `log10(GeV)`.
    d_log: f32,
}

impl EnergyFlux {
    fn build(bins: &[RayBin], flux: &FluxTable, e_cut_gev: f32) -> Self {
        let axis = &flux.log10_e_min;
        let hi = axis.last().copied().unwrap_or(4.0);
        // Sampling below the cut would spend resolution on muons that cannot be
        // stopped by any scene this app builds, and the table's own floor is a
        // harder limit than that.
        let lo = e_cut_gev
            .max(1e-3)
            .log10()
            .max(axis.first().copied().unwrap_or(-1.0));
        let d_log = ((hi - lo) / (ENERGY_NODES - 1) as f32).max(1e-6);
        let mut phi = vec![0.0f32; bins.len() * ENERGY_NODES];
        for (bin_index, bin) in bins.iter().enumerate() {
            let cos = bin.direction[1].abs().clamp(0.0, 1.0);
            let row = bin_index * ENERGY_NODES;
            for step in 0..ENERGY_NODES {
                let energy = 10f32.powf(lo + d_log * step as f32);
                phi[row + step] = flux.integral(energy, cos).max(0.0);
            }
        }
        Self {
            phi,
            log_lo: lo,
            d_log,
        }
    }

    /// `Φ(>E_cut, θ)` for one cell: how often a muon above the cut arrives.
    fn above_cut(&self, bin_index: usize) -> f32 {
        self.phi[bin_index * ENERGY_NODES]
    }

    /// Draws `E` from `Φ(>E | >E_cut)` for one cell.
    ///
    /// Inverts the tabulated integral rather than resampling the flux table: the
    /// survival probability this produces is `Φ(>E_min)/Φ(>E_cut)` to the
    /// interpolation's own accuracy, so a χ² against `λ` tests the sampler and
    /// not a second, coarser model of the spectrum.
    fn sample(&self, bin_index: usize, rng: &mut Philox) -> f32 {
        let total = self.above_cut(bin_index);
        if total <= 0.0 {
            return 10f32.powf(self.log_lo);
        }
        let row = &self.phi[bin_index * ENERGY_NODES..(bin_index + 1) * ENERGY_NODES];
        // `u` is uniform, so `P(E > e) = Φ(>e)/Φ(>E_cut)` by construction.
        let target = (1.0 - rng.uniform() as f32) * total;
        let index = row
            .partition_point(|value| *value > target)
            .min(ENERGY_NODES - 1);
        let upper = row[index];
        let lower = if index == 0 { total } else { row[index - 1] };
        let span = (lower - upper).max(f32::MIN_POSITIVE);
        let frac = ((lower - target) / span).clamp(0.0, 1.0);
        let position = if index == 0 {
            frac
        } else {
            index as f32 - 1.0 + frac
        };
        10f32.powf(self.log_lo + self.d_log * position)
    }
}

/// Generates `config.events` muons and returns the ones that reached their cell.
///
/// `opacity` is the geometry: it returns `X` in g cm⁻² along a bin's ray, which
/// is the one thing this crate cannot compute itself — the path lengths live in
/// `umbra-forward`, and the direction of that dependency is fixed. It receives
/// the bin's index as well as the bin, so a caller holding one opacity per ray
/// cell can index it directly. It is called at most once per bin, because the
/// opacity of a cell does not depend on the event.
///
/// # Panics
///
/// Panics if `config.events` does not fit in the `u32` the counts carry.
pub fn event_mc(
    bins: &[RayBin],
    flux: &FluxTable,
    config: &EventConfig,
    mut opacity: impl FnMut(usize, &RayBin) -> f32,
) -> Tracks {
    assert!(
        config.events <= u32::MAX as usize,
        "{} events exceeds the u32 count",
        config.events
    );
    let mut tracks = Tracks {
        data: Vec::new(),
        counts: vec![0; bins.len()],
        generated: config.events as u32,
    };
    let energies = EnergyFlux::build(bins, flux, config.e_cut_gev);
    // Cumulative arrival rate above the cut: `k_i · Φ(>E_cut, θ_i)`. Picking a
    // cell is then one uniform and a binary search.
    let mut prefix = Vec::with_capacity(bins.len());
    let mut total = 0.0f32;
    for (index, bin) in bins.iter().enumerate() {
        total += bin.k_scale.max(0.0) * energies.above_cut(index).max(0.0);
        prefix.push(total);
    }
    if bins.is_empty() || total <= 0.0 {
        return tracks;
    }

    let mut opacities = vec![f32::NAN; bins.len()];

    for event in 0..config.events {
        let mut rng = Philox::new(
            config.seed,
            stream_id(config.scene_key, TASK_EVENT, event as u64),
        );
        let pick = rng.uniform() as f32 * total;
        let bin_index = prefix
            .partition_point(|value| *value < pick)
            .min(bins.len() - 1);
        let bin = &bins[bin_index];
        if opacities[bin_index].is_nan() {
            opacities[bin_index] = opacity(bin_index, bin);
        }
        let crossed = opacities[bin_index];
        let energy = energies.sample(bin_index, &mut rng);
        if energy <= e_min(crossed.max(0.0), config.range_a, config.range_b) {
            continue;
        }
        tracks.counts[bin_index] = tracks.counts[bin_index].saturating_add(1);
        tracks.data.extend_from_slice(&[
            f32::from(bin.det),
            bin.origin[0],
            bin.origin[1],
            bin.origin[2],
            bin.direction[0],
            bin.direction[1],
            bin.direction[2],
            energy,
            crossed,
        ]);
    }
    tracks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flux::generate_default;

    fn bin(det: u16, direction: [f32; 3], k_scale: f32) -> RayBin {
        RayBin {
            det,
            origin: [0.0, -9.0, 0.0],
            direction,
            k_scale,
        }
    }

    fn config(events: usize, seed: u64) -> EventConfig {
        EventConfig {
            events,
            seed,
            scene_key: 11,
            // Below both thresholds the ratio test compares, so the comparison
            // is of survival, not of "the cut swallowed the threshold".
            e_cut_gev: 0.2,
            ..EventConfig::default()
        }
    }

    #[test]
    fn same_seed_reproduces_the_same_tracks() {
        let flux = generate_default();
        let bins = [bin(0, [0.0, 1.0, 0.0], 1.0), bin(1, [0.2, 0.98, 0.0], 0.5)];
        let opacity = |_, _: &RayBin| 500.0f32;
        let a = event_mc(&bins, &flux, &config(5_000, 7), opacity);
        let b = event_mc(&bins, &flux, &config(5_000, 7), opacity);
        assert_eq!(a, b, "the same seed must reproduce the same buffer");
        assert!(!a.is_empty(), "5k events through 500 g/cm² must survive");
    }

    #[test]
    fn a_different_seed_gives_a_different_sample() {
        let flux = generate_default();
        let bins = [bin(0, [0.0, 1.0, 0.0], 1.0)];
        let opacity = |_, _: &RayBin| 500.0f32;
        let a = event_mc(&bins, &flux, &config(2_000, 1), opacity);
        let b = event_mc(&bins, &flux, &config(2_000, 2), opacity);
        assert_ne!(a.data(), b.data());
        assert_eq!(a.counts().len(), b.counts().len());
    }

    #[test]
    fn thicker_rock_keeps_cells_to_the_transmission_ratio() {
        // Two cells with the same acceptance and the same zenith: the ratio of
        // survivors is the ratio of the integral fluxes above their own E_min,
        // which is the quantity the closed-form forward model is built from.
        let flux = generate_default();
        let bins = [bin(0, [0.0, 1.0, 0.0], 1.0), bin(1, [0.0, 1.0, 0.0], 1.0)];
        let thin = 800.0f32;
        let thick = 1_500.0f32;
        let opacity = move |_, ray: &RayBin| {
            if ray.det == 0 {
                thin
            } else {
                thick
            }
        };
        let tracks = event_mc(&bins, &flux, &config(200_000, 3), opacity);
        let (a, b) = (tracks.counts()[0] as f64, tracks.counts()[1] as f64);
        assert!(a > 0.0 && b > 0.0, "both cells must see muons: {a} and {b}");
        let expected = f64::from(flux.integral(e_min(thin, STANDARD_ROCK_A, STANDARD_ROCK_B), 1.0))
            / f64::from(flux.integral(e_min(thick, STANDARD_ROCK_A, STANDARD_ROCK_B), 1.0));
        let measured = a / b;
        let relative = ((measured - expected) / expected).abs();
        assert!(
            relative < 0.05,
            "survivor ratio {measured:.4} vs transmission ratio {expected:.4} \
             ({a} and {b} of 200k events)"
        );
    }

    #[test]
    fn every_survivor_cleared_the_threshold_it_was_judged_against() {
        let flux = generate_default();
        let bins = [bin(0, [0.0, 1.0, 0.0], 1.0), bin(1, [0.3, 0.95, 0.0], 0.8)];
        let opacities = [300.0f32, 2_000.0];
        let opacity = |_, ray: &RayBin| opacities[usize::from(ray.det)];
        let tracks = event_mc(&bins, &flux, &config(20_000, 5), opacity);
        assert!(!tracks.is_empty());
        for index in 0..tracks.len() {
            let track = tracks.track(index).expect("index in range");
            let threshold = e_min(track.opacity_gcm2, STANDARD_ROCK_A, STANDARD_ROCK_B);
            assert!(
                track.energy_gev > threshold,
                "track {index} carries {:.3} GeV through {:.0} g/cm², below the {:.3} GeV it needs",
                track.energy_gev,
                track.opacity_gcm2,
                threshold
            );
        }
    }

    #[test]
    fn tracks_are_packed_with_the_documented_stride() {
        let flux = generate_default();
        let bins = [bin(2, [0.0, 1.0, 0.0], 1.0)];
        let tracks = event_mc(&bins, &flux, &config(1_000, 9), |_, _| 600.0f32);
        assert_eq!(tracks.data().len(), tracks.len() * TRACK_STRIDE);
        let track = tracks.track(0).expect("at least one survivor");
        assert_eq!(track.det, 2);
        assert_eq!(track.origin, [0.0, -9.0, 0.0]);
        assert_eq!(track.direction, [0.0, 1.0, 0.0]);
        assert!((track.opacity_gcm2 - 600.0).abs() < 1e-6);
        assert!(track.energy_gev > 0.0);
        assert!(tracks.track(tracks.len()).is_none(), "past the end");
        let (data, counts) = tracks.to_arrays();
        assert_eq!(data.len() % TRACK_STRIDE, 0);
        assert_eq!(counts.len(), bins.len());
    }

    #[test]
    fn zero_acceptance_produces_no_tracks() {
        let flux = generate_default();
        let bins = [bin(0, [0.0, 1.0, 0.0], 0.0)];
        let tracks = event_mc(&bins, &flux, &config(1_000, 4), |_, _| 100.0f32);
        assert!(tracks.is_empty(), "nothing enters a zero-acceptance cell");
        assert_eq!(tracks.counts(), &[0]);
        assert_eq!(tracks.generated(), 1_000);
    }

    #[test]
    #[ignore = "timing: run with --release --ignored"]
    fn sixty_five_thousand_events_fit_in_three_hundred_milliseconds() {
        // The spec's budget for the rain visualisation. 32 cells over a scene-like
        // opacity, which is more work than the renderer's default asks for.
        let flux = generate_default();
        let bins: Vec<RayBin> = (0..32)
            .map(|index| {
                let phi = -0.4 + 0.025 * index as f32;
                bin(index as u16, [phi.sin(), phi.cos(), 0.0], 1.0)
            })
            .collect();
        let opacities: Vec<f32> = (0..32).map(|index| 400.0 + 60.0 * index as f32).collect();
        let opacity = |index: usize, _: &RayBin| opacities[index];
        let started = std::time::Instant::now();
        let tracks = event_mc(&bins, &flux, &config(65_536, 1), opacity);
        let elapsed = started.elapsed().as_secs_f64();
        assert!(!tracks.is_empty());
        assert!(
            elapsed < 0.300,
            "65 536 events took {:.1} ms (budget 300 ms)",
            elapsed * 1000.0
        );
        println!(
            "event MC: 65 536 events, {} survivors, {:.1} ms",
            tracks.len(),
            elapsed * 1000.0
        );
    }
}
