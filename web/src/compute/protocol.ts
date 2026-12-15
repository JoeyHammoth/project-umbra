/**
 * The Rust <-> TypeScript contract, transcribed from design spec §4.6.
 *
 * This file is the single source of truth for task kinds, payload shapes and
 * events. The WASM facade is versioned (`api_version()`), and the client asserts
 * the handshake at startup so a stale cached module fails loudly.
 *
 * Bulk data never passes through serde: large buffers travel as transferable
 * `ArrayBufferView`s, never as JSON.
 */

export type TaskKind =
  | 'LOAD_TABLES'
  | 'BUILD_SYSTEM'
  | 'EXPECTED'
  | 'SIMULATE'
  | 'RECON'
  | 'UNCERTAINTY'
  | 'SCAN'
  | 'LEE_CALIB'
  | 'SPRT'
  | 'MCMC'
  | 'POSTERIOR'
  | 'DESIGN'
  | 'PSF'
  | 'EVENT_MC';

export type FidelityLevel = 'L0' | 'L1' | 'L2';

export type SolverId =
  | 'a1-transmission-em'
  | 'a2-poisson-map'
  | 'a3-opacity-pdhg'
  | 'a4-sparse-deviation'
  | 'a5-plug-and-play';


export interface VoidPriorSpec {
  centre: Array<{ min: number; max: number }>;
  semi: Array<{ min: number; max: number }>;
  withNullModel: boolean;
}

/** Payloads keyed by task. */
export interface Payloads {
  LOAD_TABLES: { tableVersion: string };
  /**
   * The scene as its §8.1 **document**, not a reshaped JS object: the Rust
   * loader rejects unknown keys and checks units, so the wire form is the same
   * text as `web/src/scenes/default.json`. See `SceneSpec::from_json_str`.
   */
  BUILD_SYSTEM: { sceneJson: string };
  /**
   * `density` is an override, in g cm⁻³. Omitted, the core evaluates the scene
   * it built — so a client never needs its own rasteriser. `level` likewise
   * defaults to the scene's own fidelity.
   */
  EXPECTED: { systemKey: string; density?: ArrayBufferView; level?: FidelityLevel };
  SIMULATE: { expectedKey: string; seed: string; exposureSeconds: number };
  RECON: {
    countsKey: string;
    solver: SolverId;
    params: Record<string, number>;
    iterations: number;
  };
  /**
   * The Laplace σ map for a fit that already ran. A task of its own because it
   * costs a conjugate-gradient solve per voxel; the prior comes from the solver
   * that produced the fit, so the two cannot disagree.
   */
  /**
   * The Laplace map, plus the empirical map when `replicates` is positive.
   *
   * Each replicate re-draws the counts from the fit's own λ̂ and refits with the
   * solver that produced it, so the cost is that solver's cost per replicate.
   * Zero keeps the task at its old cost: one conjugate-gradient solve per voxel.
   */
  UNCERTAINTY: {
    countsKey: string;
    solver: SolverId;
    replicates?: number;
    /**
     * The density the page drew, carried so the task needs no worker state.
     *
     * A cached `RECON` answers from the cache without leaving its fit in the
     * worker that handles the next request, so a second question about the same
     * counts has to say which field it is about.
     */
    density?: ArrayBufferView;
    /** Steps that produced `density`; the refit runs for the same budget. */
    iterations?: number;
  };
  SCAN: { countsKey: string; scalesVoxels: number[]; profileNuisances: boolean };
  /**
   * The scan's own configuration plus a toy budget: the calibration has to run
   * the same counts, bank and λ⁰ as the scan it corrects.
   */
  LEE_CALIB: { countsKey: string; scalesVoxels: number[]; toys: number; u0: number };
  /**
   * The sequential test over stored counts. The alternative is the scan's own
   * peak, so the caller sends the bank rather than a candidate; `windows` is how
   * many exposure slices the trace has.
   */
  SPRT: { countsKey: string; scalesVoxels: number[]; windows: number };
  MCMC: { countsKey: string; prior: VoidPriorSpec; walkers: number; steps: number };
  /**
   * The sampled marginal for stored counts: one HMC chain on the same potential
   * A2's penalty defines, read as a per-voxel σ map.
   *
   * A task of its own, beside `UNCERTAINTY`, because it costs tens of seconds
   * rather than one conjugate-gradient solve per voxel — so the page pays for it
   * only when the reader asks. `steps`, `leapfrogs`, `warmup` and `thin` are the
   * chain's budget; the campaign's 6 000 / 12 / 1 000 / 3 is the one that has a
   * recorded row, and a shorter one is confidently wrong rather than cheaper.
   */
  POSTERIOR: {
    countsKey: string;
    steps: number;
    leapfrogs: number;
    warmup: number;
    thin: number;
  };
  /**
   * A9 placement over the candidates `edge_candidates` derives from the scene:
   * `candidateCount` positions along the bottom edge, a three-void prior with
   * equal weights, and the utility scale `kappa`.
   */
  DESIGN: { sceneKey: string; candidateCount: number; kappa: number };
  /** A10's local response and coverage rose for one voxel of a built system. */
  PSF: { systemKey: string; voxel: number };
  EVENT_MC: { sceneKey: string; seed: string; tracks: number };
}

/** Results keyed by task. */
export interface Results {
  LOAD_TABLES: { tableVersion: string; bytes: number };
  BUILD_SYSTEM: {
    systemKey: string;
    rows: number;
    cols: number;
    nnz: number;
    /**
     * Voxels per axis. `cols` is the total, which a renderer can size a buffer
     * with but not lay out; the layout comes from the rasteriser that built the
     * operator rather than from a second parse of the scene in JavaScript.
     */
    grid: [number, number];
    /**
     * Which wasm build the worker loaded: `simd` when `WebAssembly.validate`
     * accepted the `simd128` probe, `scalar` otherwise. Absent when a caller
     * uses the handler without a module, as the unit tests do.
     */
    module?: 'simd' | 'scalar';
  };
  EXPECTED: { lambda: ArrayBufferView };
  SIMULATE: { counts: Uint32Array };
  RECON: { density: ArrayBufferView; iterations: number; objective: number | null };
  UNCERTAINTY: {
    /** Per-voxel σ in g cm⁻³; `NaN` where no ray constrains the voxel. */
    sigma: ArrayBufferView;
    /** Voxels the geometry cannot see. */
    unconstrained: number;
    /** Whether the diagonal solve met its tolerance. */
    converged: boolean;
    /**
     * Per-voxel σ from refitting Poisson draws of the fit's own λ̂. Absent when
     * no replicates were asked for; present and the same length as `sigma`
     * otherwise, so a renderer that reads it never has to guess the grid.
     */
    bootstrapSigma?: ArrayBufferView;
    /** 16th percentile of those refits, per voxel. */
    bootstrapLower?: ArrayBufferView;
    /** 84th percentile of those refits, per voxel. */
    bootstrapUpper?: ArrayBufferView;
    /** Replicates that produced a refit; 0 when only the Laplace map ran. */
    bootstrapReplicates?: number;
    /** Cost of one replicate, or `-1` in the browser build, which is untimed. */
    bootstrapMsPerReplicate?: number;
    /** Mean absolute bias of the refits about the estimate, in g cm⁻³. */
    bootstrapBias?: number;
    /** Largest relative disagreement with the Laplace map. */
    bootstrapWorstRatio?: number;
  };
  POSTERIOR: {
    /** Per-voxel σ of the marginal, in g cm⁻³. */
    sigma: ArrayBufferView;
    /** 15.87th percentile of the marginal, per voxel. */
    lower: ArrayBufferView;
    /** 84.13th percentile of the marginal, per voxel. */
    upper: ArrayBufferView;
    /** Voxels whose marginal never moved; a bar of zero would be a claim. */
    frozen: number;
    /** Trajectories run, warmup included. */
    trajectories: number;
    /** Draws kept per voxel after thinning. */
    samples: number;
  };
  SCAN: {
    z: ArrayBufferView;
    alphaHat: ArrayBufferView;
    maxZ: number;
    voxel: number;
    peakAlpha: number;
    peakP: number;
    /**
     * Transpose and back projection, in milliseconds — or `-1` in the browser.
     *
     * `wasm32-unknown-unknown` has no `Instant::now`, so the scan runs untimed
     * there. Reporting a measured `0` would read as "too fast to measure" when
     * the truth is "not measured at all", and the spec §6.5 budget is about the
     * correlation, so a fabricated zero would be exactly the wrong answer.
     */
    setupMs: number;
    correlateMs: number;
  };
  LEE_CALIB: {
    /** Global `p` at 0, 0.05, …, 6 sigma: the toys' maximum-`Z` null. */
    globalPValues: ArrayBufferView;
    /** The observed scan's peak, so the curve cannot be paired with another. */
    peakZ: number;
    /** Empirical global `p` at that peak. */
    globalPAtPeak: number;
    /** Toys the peak was matched or beaten by. */
    toysAtOrAbovePeak: number;
    toys: number;
    /** The largest maximum in the null. */
    maxToyZ: number;
    /**
     * Extrapolated global-3σ threshold, or `null` when the Euler anchor never
     * fired — extrapolating from zero excursion sets would return the local `p`
     * under the label "global".
     */
    zAt3Sigma: number | null;
    /** Toys above the anchor; the support behind `zAt3Sigma`. */
    toysAboveU0: number;
    /**
     * Mean Euler characteristic at the anchor: the normalisation the
     * Gross–Vitells extrapolation scales by. Drawn, so it crosses the wire
     * rather than being re-derived in JavaScript.
     */
    meanEulerAtU0: number;
    /**
     * Standard error of that mean: the model's own width, drawn as a band so
     * the branch is not read as a normalisation measured without error.
     */
    eulerStderr: number;
  };
  /**
   * The running log-likelihood ratio, one `llr` per exposure window, with the
   * Wald band it was tested against. A stopped trace ends on the boundary it
   * names; `stoppedAt` is `null` when the stream ran out of windows inside the
   * band, which is undecided rather than a null result.
   */
  SPRT: {
    llr: ArrayBufferView;
    upper: number;
    lower: number;
    stoppedAt: number | null;
    crossing: 'upper' | 'lower' | 'none';
    windowS: number;
    windows: number;
    /** Template centre the alternative sits at, from the same scan. */
    voxel: number;
    alpha: number;
  };
  MCMC: {
    /** Post-burn-in samples, nine values each: centre, semi-axes, angles. */
    samples: ArrayBufferView;
    /** 16–84th percentile interval of each centre coordinate, `[min, max, …]`. */
    centre: ArrayBufferView;
    /** The same for each semi-axis. */
    semi: ArrayBufferView;
    /** Worst split-`R̂`; above 1.1 the sampler refuses to summarise. */
    rHat: number;
    /** Worst integrated autocorrelation time. */
    tau: number;
    /** Fraction of stretch proposals accepted. */
    acceptance: number;
    /** False means `centre`/`semi` are `NaN` and no summary exists. */
    converged: boolean;
    /** Nested-sampling `ln Z` over the same prior and likelihood. */
    logEvidence: number | null;
    /**
     * `ln BF` against no void. A different question from the scan's `Z`: it
     * compares two models' predictive performance, not the probability of the
     * data under one of them.
     */
    logBayesFactor: number | null;
  };
  DESIGN: {
    /** Asimov utility of each candidate placed alone, in candidate order. */
    utility: ArrayBufferView;
    /** All candidate indices, in greedy placement order. */
    greedyOrder: number[];
  };
  PSF: {
    /** Local point-spread function, one entry per voxel. */
    psf: ArrayBufferView;
    /** Coverage rose packed as `[az, zen, weight]` triples, heaviest bin first. */
    coverage: ArrayBufferView;
  };
  /**
   * One packed buffer of survivors, `stride` floats per track:
   * detector, origin `x y z`, direction `x y z`, energy in GeV, opacity in
   * g cm⁻². The stride crosses the wire rather than living here, so a renderer
   * that reads the wrong one fails loudly instead of drawing nine-fluorine noise.
   */
  EVENT_MC: {
    tracks: ArrayBufferView;
    counts: Uint32Array;
    stride: number;
    /** Muons drawn, before survival. */
    generated: number;
    /** Muons that reached their cell. */
    survivors: number;
  };
}

export type PayloadOf<K extends TaskKind> = Payloads[K];
export type ResultOf<K extends TaskKind> = Results[K];

export type Ok<T> = { ok: true; result: T };
export type Err = { ok: false; code: string; message: string };
export type TaskResult<T> = Ok<T> | Err;

export interface TaskRequest<K extends TaskKind = TaskKind> {
  /** Request id, so progress events can be matched and cancellations routed. */
  id: string;
  kind: K;
  /** Content hash of the inputs: identical keys share a cached result. */
  key: string;
  /** 0 = interactive, 2 = background. */
  priority: 0 | 1 | 2;
  payload: PayloadOf<K>;
}

export type TaskEvent =
  | { id: string; type: 'progress'; frac: number; snapshot?: ArrayBufferView }
  | { id: string; type: 'result'; result: ResultOf<TaskKind>; transfer?: ArrayBuffer[] }
  | { id: string; type: 'error'; code: string; message: string };

/** Pipeline stages, in the order the ComputeBus runs them. */
export const PIPELINE_STAGES: ReadonlyArray<{ kind: TaskKind; detail: string }> = [
  { kind: 'LOAD_TABLES', detail: 'Flux and range tables, cached in IndexedDB' },
  { kind: 'BUILD_SYSTEM', detail: 'DDA traversal → CSR path-length operator' },
  { kind: 'EXPECTED', detail: 'Opacity → E_min → integral flux → λ' },
  { kind: 'SIMULATE', detail: 'Checkpointed Poisson counts for any exposure' },
  { kind: 'RECON', detail: 'A1–A5 density reconstruction' },
  { kind: 'UNCERTAINTY', detail: 'Per-voxel Laplace σ for a finished fit' },
  { kind: 'SCAN', detail: 'Multi-scale template scan with nuisance profiling' },
  { kind: 'LEE_CALIB', detail: 'Look-elsewhere correction (MC + Euler characteristic)' },
  { kind: 'SPRT', detail: 'Sequential log-likelihood ratio with Wald boundaries (A8)' },
  { kind: 'MCMC', detail: 'Parametric ellipse posterior (A7), gated on split-R̂' },
  { kind: 'DESIGN', detail: 'Asimov utility map and greedy next-detector order' },
  { kind: 'PSF', detail: 'Fisher sensitivity, local PSF and coverage rose' },
  { kind: 'EVENT_MC', detail: 'Event-level muon tracks for the rain visualisation' },
];
