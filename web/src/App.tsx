import { Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { CharacteriseView } from './CharacteriseView';
import { DensityView } from './DensityView';
import { DetectView } from './DetectView';
import { DesignView } from './DesignView';
import { McmcCard } from './McmcCard';
import { MuonFigure } from './MuonFigure';
import { Observatory } from './Observatory';
import { PosteriorView } from './PosteriorView';
import { RainView } from './RainView';
import { ThemeToggle } from './ThemeToggle';
import { Timeline } from './Timeline';
import { THEME } from './theme';

// three.js is a lazily imported chunk: it is only needed once the event sample
// exists, and the landing route's payload budget should not pay for it.
const Rain3D = lazy(() => import('./Rain3D'));
import { TaskFailure, contentKey } from './compute/bus';
import { createBrowserCompute } from './compute/compute';
import type { BrowserCompute, CacheKind } from './compute/compute';
import { PIPELINE_STAGES } from './compute/protocol';
import type { TaskKind, TaskRequest } from './compute/protocol';
import { NOMINAL_3_SIGMA } from './plot';
import { recordedVerdict, recordedVerdicts } from './recorded';
import { emptyTail, wilsonInterval } from './resolution';
import { decodeShare, encodeShare } from './share';
import sceneJson from './scenes/default.json?raw';

/** The exposure the page opens on, in seconds. */
const DEFAULT_EXPOSURE = 3600;
const MIN_EXPOSURE = 600;
const MAX_EXPOSURE = 86_400;
const EXPOSURE_STEP = 600;

/**
 * Toys the page's look-elsewhere calibration runs.
 *
 * Two hundred is enough to say whether this peak is ordinary, in one worker and
 * well under a second; the campaign that pins the 3σ rate needs 10⁵ and runs in
 * CI (§10.3), not here.
 */
const LEE_TOYS = 200;

/** Where the Euler characteristic is measured, in sigma. */
const LEE_U0 = 2.5;

/**
 * Toy counts the page offers.
 *
 * The coarse end answers "is this peak ordinary?" in milliseconds; the fine end
 * costs more and buys a smaller Monte Carlo step. The measured cost is printed
 * beside the control, so the trade is visible instead of assumed.
 */
const TOY_CHOICES = [50, 200, 500, 1000];

/**
 * Replicates the button refits for the empirical σ map.
 *
 * Each one is a full solver run, so the cost is linear in this number and the
 * page has no clock to report it with (the browser build of the bootstrap runs
 * untimed). Sixteen is enough to see that the empirical map disagrees with the
 * Laplace one; it is not enough to quote a coverage rate, which is why the
 * caption points at the campaign rather than reading the page as one.
 */
const BOOTSTRAP_REPLICATES = 16;

/**
 * The exact posterior's own measurements on this scene.
 *
 * Recorded in `docs/calibration/posterior-l0.md`: Hamiltonian Monte Carlo on the
 * same potential A2 minimises, 6 000 trajectories × 12 leapfrogs, 3 datasets,
 * seed 0xb, 641 observable voxels.
 *
 * These are shown *beside* the bars rather than used as them, and that is a
 * measured decision. A chain that fits the data costs tens of seconds, and a
 * card-sized budget cannot be substituted: the campaign records 400 trajectories
 * with `R̂` 1.000 while the sampled mean fits 5 900 nats worse than the truth,
 * and 2 000 still missing it by 4 700 — two chains can agree with each other in
 * the same wrong valley. A two-chain card computation would block for ~30 s and
 * return a confident answer to the wrong question, so the card keeps the Laplace
 * bars, which are instant, and states how far they are from the exact ones.
 */
const SAMPLED_POSTERIOR = {
  coverage: 0.69,
  low: 0.669,
  high: 0.71,
  p16: 0.191,
  p50: 0.669,
  p84: 1.37,
} as const;

/**
 * The chain the on-demand button runs: the campaign's budget, not a cheaper one.
 *
 * 6 000 trajectories, 12 leapfrogs, 1 000 warmup and every third draw kept is
 * the configuration `docs/calibration/posterior-l0.md` records. At 2 000 the
 * campaign's own note says the fit is 4 700 nats worse than the truth's with
 * `R̂` still printing 1.000, so a short chain is a confident wrong answer rather
 * than a cheaper right one. Measured in the wasm build: 11.5 s for this scene's
 * 1 024 voxels, which is the "about 12 s" in the button's label.
 */
const POSTERIOR_CHAIN = { steps: 6000, leapfrogs: 12, warmup: 1000, thin: 3 } as const;

/**
 * One chain's σ map, with the wait it cost.
 *
 * `reused` is not the bus answering from its own store: it says this run took a
 * map an earlier run on the same counts produced, so the caption can report a
 * wait that already happened instead of one it did not measure.
 */
type SampledMap = {
  sigma: Float32Array;
  lower: Float32Array;
  upper: Float32Array;
  frozen: number;
  samples: number;
  seconds: number;
  reused: boolean;
};

/** Midpoint of one axis' flattened `[min, max]` interval. */
function midpoint(flat: Float32Array, axis: number): number {
  const low = flat[axis * 2] ?? Number.NaN;
  const high = flat[axis * 2 + 1] ?? Number.NaN;
  return (low + high) / 2;
}

/** A rate as `1.28e-3`, the way the campaign report quotes it. */
function formatRate(rate: number): string {
  return rate.toExponential(2);
}

/** Seconds as hours, which is how a muon exposure is usually quoted. */
function formatExposure(seconds: number): string {
  return `${(seconds / 3600).toFixed(1)} h`;
}

/**
 * The reconstruction, as soon as `RECON` returns.
 *
 * The committed state is one consistent universe — density, scan, bars, chain —
 * and only exists after the last stage. The density itself is finished much
 * earlier: on a cold load `RECON` lands around a fifth of the way into the
 * chain, and the σ solve, the scan, the ellipse posterior, the toys and the
 * event sample are what follow. This carries that field from `RECON` to the
 * commit, so the thing the page is about is drawn while the rest runs. Nothing
 * else is taken with it: the scan, the bars and the ellipse in `shown` describe
 * the previous field, and drawing them beside a new one would pair a picture
 * with a measurement of different data.
 */
type DensityPreview = {
  density: Float32Array;
  /** Voxels per row; the height follows from the field's length. */
  width: number;
  /** Voxels in total, for the caption. */
  cols: number;
  /** Steps the solver took on this field. */
  steps: number;
  /** Exposure the counts were drawn at, in seconds. */
  exposure: number;
};

type BuildState =
  | { status: 'running' }
  | {
      status: 'ok';
      /** The content key the worker holds the operator under. */
      systemKey: string;
      /** Which wasm build the worker loaded: chosen by the SIMD probe. */
      module: 'simd' | 'scalar' | null;
      rows: number;
      cols: number;
      /** Voxels per row, as the rasteriser laid them out. */
      grid: number;
      nnz: number;
      lambda: ArrayBufferView;
      counts: Uint32Array;
      density: Float32Array;
      /** The scan's `Z` at every voxel, so the view can draw the statistic. */
      z: Float32Array;
      /** Per-voxel Laplace σ for that fit; `NaN` where no ray constrains it. */
      sigma: Float32Array;
      /** How many voxels the geometry cannot constrain. */
      sigmaUnconstrained: number;
      /** Whether the σ solve met its tolerance. */
      sigmaConverged: boolean;
      /** The empirical σ map, present only when the reader asked for refits. */
      bootstrap: {
        sigma: Float32Array | null;
        lower: Float32Array | null;
        upper: Float32Array | null;
        replicates: number;
        bias: number;
        worstRatio: number;
      };
      /** A7's ellipse posterior: `[min, max]` per axis, flattened. */
      mcmc: {
        centre: Float32Array;
        semi: Float32Array;
        /** Raw post-burn-in draws, nine floats each: centre, semi-axes, angles. */
        chain: Float32Array;
        rHat: number;
        tau: number;
        acceptance: number;
        converged: boolean;
        samples: number;
        logBayesFactor: number | null;
        /** Round trip of the task, including the nested evidence run. */
        ms: number;
      };
      /** A8's sequential trace for the scan's peak. */
      timeline: {
        llr: Float32Array;
        upper: number;
        lower: number;
        stoppedAt: number | null;
        crossing: 'upper' | 'lower' | 'none';
        windowS: number;
        windows: number;
        voxel: number;
        alpha: number;
      };
      /** A12's event sample: individuals, not counts. */
      rain: {
        tracks: Float32Array;
        stride: number;
        generated: number;
        survivors: number;
        ms: number;
      };
      steps: number;
      objective: number | null;
      peakZ: number;
      peakVoxel: number;
      peakAlpha: number;
      /** The look-elsewhere calibration: what the whole search does under H0. */
      lee: {
        peakZ: number;
        globalPAtPeak: number;
        toysAtOrAbovePeak: number;
        toys: number;
        maxToyZ: number;
        zAt3Sigma: number | null;
        toysAboveU0: number;
        /** Mean Euler characteristic at the anchor, for the drawn model. */
        meanEulerAtU0: number;
        /** Its standard error, drawn as a band around that model. */
        eulerStderr: number;
        /** Global `p` at 0, 0.05, …, 6σ, for the drawn curve. */
        curve: Float32Array;
        /** Round trip of the calibration, measured here because wasm has no clock. */
        ms: number;
      };
    }
  | { status: 'failed'; code: string; message: string };

function describe(state: BuildState, cache: CacheKind | null): string {
  switch (state.status) {
    case 'running':
      return 'Assembling the default scene…';
    case 'ok': {
      // The point of the transfer list is that these arrive as typed arrays and
      // not as objects; saying so in the status line makes a regression visible
      // instead of merely slower.
      const lambda = state.lambda instanceof Float32Array ? state.lambda : null;
      const counts = state.counts instanceof Uint32Array ? state.counts : null;
      const density = state.density instanceof Float32Array ? state.density : null;
      if (!lambda || !counts || !density) {
        return (
          `bulk data came back as ${state.lambda?.constructor?.name ?? 'nothing'}, ` +
          `${state.counts?.constructor?.name ?? 'nothing'} and ` +
          `${state.density?.constructor?.name ?? 'nothing'}: it must be transferred as typed arrays`
        );
      }
      const events = counts.reduce((total, count) => total + count, 0);
      const objective =
        state.objective === null ? '' : `, objective ${state.objective.toPrecision(6)}`;
      // The scan's own timings are not in this line: the browser build has no
      // clock, so the worker reports `-1` rather than a measured zero.
      const scan =
        ` · Z peak ${state.peakZ.toFixed(2)} at voxel ${state.peakVoxel}` +
        ` (α̂ ${state.peakAlpha.toFixed(2)})`;
      return (
        `Assembled ${state.rows} rays × ${state.cols} voxels, ${state.nnz} non-zero path lengths · ` +
        `λ Float32Array(${lambda.length}) · counts Uint32Array(${counts.length}), ${events} events · ` +
        `ρ Float32Array(${density.length}) after ${state.steps} steps${objective}${scan}` +
        (cache === null ? '' : ` · cached in ${cache}`)
      );
    }
    case 'failed':
      return `${state.code}: ${state.message}`;
  }
}

/** Which portfolio view the reader is looking at. */
type ViewId = 'instrument' | 'detect' | 'design' | 'characterise' | 'posterior';

const VIEWS: ReadonlyArray<{ id: ViewId; label: string }> = [
  { id: 'instrument', label: 'Instrument' },
  { id: 'detect', label: 'Detect' },
  { id: 'design', label: 'Design' },
  { id: 'characterise', label: 'Characterise' },
  { id: 'posterior', label: 'Posterior' },
];

/**
 * The landing page: five stages running for real, and the reconstruction drawn.
 *
 * `BUILD_SYSTEM` → `EXPECTED` → `SIMULATE` → `RECON` → `SCAN` runs on mount rather
 * than behind a button, so the wiring is exercised every time the page loads: a
 * broken worker, a mismatched module or a protocol slip says so instead of
 * leaving a plausible looking scaffold.
 *
 * The exposure slider re-runs the same sequence with a different `SIMULATE` key.
 * Nothing upstream of it changes identity — the operator and λ are content
 * addressed, so only the counts, the density and the scan are recomputed — and
 * the bus caches at 3600 s, so returning to the opening exposure is instant.
 */
export function App() {
  // A shared link reproduces its scene and exposure. Anything unreadable opens
  // the default scene rather than half of one.
  const shared = useMemo(
    () => (typeof window === 'undefined' ? null : decodeShare(window.location.hash)),
    [],
  );
  const opening = shared
    ? Math.min(MAX_EXPOSURE, Math.max(MIN_EXPOSURE, shared.exposure))
    : DEFAULT_EXPOSURE;
  const [state, setState] = useState<BuildState>({ status: 'running' });
  // The newest field to draw, and whether a chain is still running. The pair is
  // what lets the density paint before the page can describe the run it belongs
  // to; see `DensityPreview`.
  const [preview, setPreview] = useState<DensityPreview | null>(null);
  const [busy, setBusy] = useState(true);
  const [cache, setCache] = useState<CacheKind | null>(null);
  const [view, setView] = useState<ViewId>('instrument');
  // A9's placement over the scene's bottom-edge candidate ring: the reader picks
  // how many candidates and the utility scale, and the task re-runs on the new
  // content key. The defaults match the wasm façade's documented case.
  const [designCandidates, setDesignCandidates] = useState(16);
  const [designKappa, setDesignKappa] = useState(1e5);
  const [design, setDesign] = useState<{
    utility: Float32Array;
    greedyOrder: number[];
    candidates: number;
    kappa: number;
    ms: number;
  } | null>(null);
  const [designError, setDesignError] = useState<string | null>(null);
  // A10's local response for one voxel. The starting voxel is the scan peak the
  // browser check pins; the reader moves it by clicking the PSF grid or with the
  // slider, which is the same control for a keyboard and a screen reader.
  const [psfVoxel, setPsfVoxel] = useState(529);
  const [psf, setPsf] = useState<{
    psf: Float32Array;
    coverage: Float32Array;
    voxel: number;
    ms: number;
  } | null>(null);
  const [psfError, setPsfError] = useState<string | null>(null);
  const [requested, setRequested] = useState(opening);
  const [exposure, setExposure] = useState(opening);
  const [leeToys, setLeeToys] = useState(LEE_TOYS);
  // Zero keeps the page's default cost; the button re-runs one task because
  // everything upstream of `UNCERTAINTY` shares its content key.
  const [bootstrapReplicates, setBootstrapReplicates] = useState(0);
  /**
   * How many times the reader asked for the exact posterior; each asks again.
   *
   * A count rather than a flag so the button stays live once a map is on screen:
   * a control that disappeared after use would also remove a tab stop, and the
   * page's keyboard path is a thing the browser check measures.
   */
  const [sampleRuns, setSampleRuns] = useState(0);
  /** The sampled marginal, with the wait this machine actually paid for it. */
  const [sampled, setSampled] = useState<SampledMap | null>(null);
  /**
   * Chains already run in this session, by the counts they describe.
   *
   * Once the reader has asked for the sampled bars, every later run of the
   * pipeline includes a chain — and moving the exposure away and back is the
   * same counts under the same content key. Keeping the map here means returning
   * to an exposure redraws a picture instead of paying 12 s for it again.
   */
  const sampledCache = useRef(new Map<string, SampledMap>());
  // The scene document the whole page runs on. The Observatory edits the
  // detector pose; every stage downstream is content addressed, so a moved
  // detector rebuilds the operator and leaves the flux table alone.
  const [scene, setScene] = useState(shared?.scene ?? sceneJson);
  const grid = useMemo(
    () =>
      (
        JSON.parse(scene) as {
          grid: { origin_m: [number, number]; h_m: number; n?: [number, number] };
        }
      ).grid,
    [scene],
  );
  // Both rain views describe the same slice: the scene's own grid, not a
  // renderer's idea of where the voxels are.
  const rainGeometry = useMemo(
    () => ({
      width: grid.n?.[0] ?? 1,
      height: grid.n?.[1] ?? 1,
      origin: grid.origin_m,
      h: grid.h_m,
    }),
    [grid],
  );
  // Whether this browser can draw the tracks as geometry. Probed once, because
  // a context is expensive to create and the answer does not change.
  const webgl = useMemo(() => {
    if (typeof document === 'undefined') return false;
    try {
      return Boolean(document.createElement('canvas').getContext('webgl2'));
    } catch {
      return false;
    }
  }, []);
  const started = useRef<Promise<BrowserCompute> | null>(null);
  // Chains run one at a time. The pool schedules any task on any free worker,
  // so two chains building the same keys at once would answer the second from
  // the cache and leave its worker without the state its next task needs.
  const chain = useRef<Promise<void>>(Promise.resolve());
  // The first chain after a load rebuilds the workers' state. A cached result
  // is data, not an operator, λ or counts: those live in the worker that built
  // them, so the first chain recomputes them and only them. See `prime` below.
  const rebuilding = useRef(true);

  /**
   * One bus for the page's lifetime: a slider move must not spawn a new pool.
   *
   * Stable identity matters as a prop: the Observatory rebuilds on it, and a new
   * function per render would re-run its pipeline on every parent render.
   */
  const compute = useCallback(
    (): Promise<BrowserCompute> => (started.current ??= createBrowserCompute()),
    [],
  );

  useEffect(() => {
    const created = compute();
    return () => {
      void created.then(({ bus }) => bus.close());
    };
  }, []);

  // The URL is the share button. Written whenever the settled state changes, so
  // a copied address is always the universe on screen; replaced rather than
  // pushed, so dragging the exposure does not fill the back button with history.
  useEffect(() => {
    if (typeof window === 'undefined') return;
    const hash = encodeShare({ scene, exposure });
    if (window.location.hash !== hash) {
      window.history.replaceState(null, '', hash);
    }
  }, [scene, exposure]);

  // A drag fires dozens of input events; the pipeline should run once it stops.
  // The image keeps showing the previous exposure until the new one lands.
  useEffect(() => {
    if (requested === exposure) return;
    const timer = setTimeout(() => setExposure(requested), 200);
    return () => clearTimeout(timer);
  }, [requested, exposure]);

  useEffect(() => {
    let live = true;
    void (async () => {
      const previous = chain.current;
      let release = () => {};
      chain.current = new Promise<void>((resolve) => {
        release = resolve;
      });
      await previous;
      if (!live) {
        release();
        return;
      }
      try {
        const { bus, cache: kind } = await compute();
        if (!live) return;
        setCache(kind);
        setBusy(true);
        /**
         * The first chain after a load primes the worker, not the whole chain.
         *
         * An operator, its λ and its counts are worker state, not data: a cached
         * `BUILD_SYSTEM` hands back a key whose operator no worker holds, and the
         * next stateful task fails with `unknown_system` or `unknown_counts`.
         * Those three cost milliseconds, so a revisit runs them again and every
         * stage behind them — the reconstruction, the σ map, the chain, the toys
         * — is answered from IndexedDB. Rebuilding all ten is what made a revisit
         * pay the whole 15 s chain.
         */
        const prime = <K extends TaskKind>(task: TaskRequest<K>) =>
          bus.submit(task, rebuilding.current ? { fresh: true } : {});
        const submit = <K extends TaskKind>(task: TaskRequest<K>) => bus.submit(task);
        const rebuild = rebuilding.current;

        const buildPayload = { sceneJson: scene };
        const build = await prime({
          id: crypto.randomUUID(),
          kind: 'BUILD_SYSTEM',
          // The key is the hash of what the task reads, so an identical scene
          // shares a cached operator.
          key: await contentKey('BUILD_SYSTEM', buildPayload),
          priority: 0,
          payload: buildPayload,
        });

        // No density: the core evaluates the scene it just built.
        const expectedPayload = { systemKey: build.systemKey };
        const expectedKey = await contentKey('EXPECTED', expectedPayload);
        const expected = await prime({
          id: crypto.randomUUID(),
          kind: 'EXPECTED',
          key: expectedKey,
          priority: 0,
          payload: expectedPayload,
        });

        const simulatePayload = { expectedKey, seed: '7', exposureSeconds: exposure };
        const countsKey = await contentKey('SIMULATE', simulatePayload);
        const counts = await prime({
          id: crypto.randomUUID(),
          kind: 'SIMULATE',
          key: countsKey,
          priority: 0,
          payload: simulatePayload,
        });

        // A2 rather than A1 because the default scene is L1 and A1's model is
        // Beer–Lambert: the core refuses that combination instead of fitting it.
        const reconPayload = {
          countsKey,
          solver: 'a2-poisson-map' as const,
          params: {},
          iterations: 20,
        };
        const recon = await submit({
          id: crypto.randomUUID(),
          kind: 'RECON',
          key: await contentKey('RECON', reconPayload),
          priority: 0,
          payload: reconPayload,
        });
        // The picture is ready; everything below it is a measurement *about*
        // this field rather than part of it.
        if (live) {
          setPreview({
            density: recon.density as Float32Array,
            width: build.grid[0],
            cols: build.cols,
            steps: recon.iterations,
            exposure,
          });
        }

        // The error bars are a task of their own: one CG solve per voxel, and
        // the fit they describe is already in the worker under this key.
        // The error bars carry the field they describe. A `RECON` answered from
        // the cache leaves no fit in whichever worker gets the next task, so the
        // request cannot depend on one: offline — or on any revisit after the
        // cache is warm — that dependency is `unknown_fit`.
        const sigmaPayload = {
          countsKey,
          solver: 'a2-poisson-map' as const,
          replicates: bootstrapReplicates,
          density: recon.density,
          iterations: recon.iterations,
        };
        const sigma = await submit({
          id: crypto.randomUUID(),
          kind: 'UNCERTAINTY',
          key: await contentKey('UNCERTAINTY', sigmaPayload),
          priority: 0,
          payload: sigmaPayload,
        });

        // The sampled marginal, when the reader asked for it: one chain at the
        // campaign's budget, timed here because `wasm32` has no clock and the
        // boundary cannot report a wait it did not measure. A sample that fails
        // does not fail the page — everything above is already drawn — so this
        // is caught and reported in place rather than thrown into the build's
        // error path.
        let sample: SampledMap | null = null;
        if (sampleRuns > 0) {
          const kept = sampledCache.current.get(countsKey);
          if (kept) {
            sample = { ...kept, reused: true };
          } else {
            const started = performance.now();
            const posterior = await submit({
              id: crypto.randomUUID(),
              kind: 'POSTERIOR',
              key: await contentKey('POSTERIOR', { countsKey, ...POSTERIOR_CHAIN }),
              priority: 1,
              payload: { countsKey, ...POSTERIOR_CHAIN },
            });
            sample = {
              sigma: posterior.sigma as Float32Array,
              lower: posterior.lower as Float32Array,
              upper: posterior.upper as Float32Array,
              frozen: posterior.frozen as number,
              samples: posterior.samples as number,
              seconds: (performance.now() - started) / 1000,
              reused: false,
            };
            sampledCache.current.set(countsKey, sample);
          }
        }

        // A6 asks where a deficit of the reference density would fit best. The
        // corridor in the default scene is 1 m wide, which is two voxels at the
        // grid's 0.5 m, so the bank spans one and two.
        const scanPayload = { countsKey, scalesVoxels: [1, 2], profileNuisances: false };
        const scan = await submit({
          id: crypto.randomUUID(),
          kind: 'SCAN',
          key: await contentKey('SCAN', scanPayload),
          priority: 0,
          payload: scanPayload,
        });

        // A7 asks a different question of the same counts: fit one ellipse
        // rather than a voxel field. The prior is the slab's own extent; the
        // corridor is a capsule, so the ellipse is an approximation and the card
        // says so.
        const mcmcPayload = {
          countsKey,
          prior: {
            centre: [
              { min: -6, max: 6 },
              { min: -1.5, max: 1.5 },
              { min: 0, max: 0 },
            ],
            semi: [
              { min: 0.2, max: 3 },
              { min: 0.2, max: 2 },
              { min: 1, max: 1 },
            ],
            withNullModel: false,
          },
          walkers: 20,
          steps: 400,
        };
        const mcmcStarted = performance.now();
        const mcmc = await submit({
          id: crypto.randomUUID(),
          kind: 'MCMC',
          key: await contentKey('MCMC', mcmcPayload),
          priority: 0,
          payload: mcmcPayload,
        });
        const mcmcMs = performance.now() - mcmcStarted;

        // The look-elsewhere correction: the same bank over background-only toys
        // drawn from the λ⁰ the data was tested against. Without it the page
        // would quote a local `Z` as though it were a claim about one position.
        const leePayload = {
          countsKey,
          scalesVoxels: [1, 2],
          toys: leeToys,
          u0: LEE_U0,
        };
        const leeStarted = performance.now();
        const lee = await submit({
          id: crypto.randomUUID(),
          kind: 'LEE_CALIB',
          key: await contentKey('LEE_CALIB', leePayload),
          priority: 0,
          payload: leePayload,
        });
        const leeMs = performance.now() - leeStarted;

        // A8 asks the sequential question of the same counts, and it asks it
        // about the peak `SCAN` just found: the alternative is that template at
        // the amplitude the scan fitted, so only the bank is sent. Twenty-four
        // windows shape a path a reader can see and cost one walk over the
        // counts; the counts themselves are split, not re-simulated.
        const srtPayload = { countsKey, scalesVoxels: [1, 2], windows: 24 };
        const srt = await submit({
          id: crypto.randomUUID(),
          kind: 'SPRT',
          key: await contentKey('SPRT', srtPayload),
          priority: 1,
          payload: srtPayload,
        });

        // A12: the events the counts are a summary of. This is the only stage
        // whose result is a picture of individual muons rather than a field, and
        // its tracks arrive packed in one buffer.
        const eventPayload = { sceneKey: build.systemKey, seed: '11', tracks: 20_000 };
        const rainStarted = performance.now();
        const rain = await submit({
          id: crypto.randomUUID(),
          kind: 'EVENT_MC',
          key: await contentKey('EVENT_MC', eventPayload),
          priority: 2,
          payload: eventPayload,
        });
        const rainMs = performance.now() - rainStarted;

        if (live) {
          if (rebuild) rebuilding.current = false;
          setBusy(false);
          setSampled(sample);
          setState({
            status: 'ok',
            systemKey: build.systemKey,
            module: build.module ?? null,
            rows: build.rows,
            cols: build.cols,
            grid: build.grid[0],
            nnz: build.nnz,
            lambda: expected.lambda,
            counts: counts.counts,
            density: recon.density as Float32Array,
            z: scan.z as Float32Array,
            sigma: sigma.sigma as Float32Array,
            sigmaUnconstrained: sigma.unconstrained,
            sigmaConverged: sigma.converged,
            bootstrap: {
              sigma: (sigma.bootstrapSigma as Float32Array | undefined) ?? null,
              lower: (sigma.bootstrapLower as Float32Array | undefined) ?? null,
              upper: (sigma.bootstrapUpper as Float32Array | undefined) ?? null,
              replicates: sigma.bootstrapReplicates ?? 0,
              bias: sigma.bootstrapBias ?? Number.NaN,
              worstRatio: sigma.bootstrapWorstRatio ?? Number.NaN,
            },
            mcmc: {
              centre: mcmc.centre as Float32Array,
              semi: mcmc.semi as Float32Array,
              chain: mcmc.samples as Float32Array,
              rHat: mcmc.rHat as number,
              tau: mcmc.tau as number,
              acceptance: mcmc.acceptance as number,
              converged: mcmc.converged as boolean,
              samples: (mcmc.samples as Float32Array).length / 9,
              logBayesFactor: (mcmc.logBayesFactor as number | null | undefined) ?? null,
              ms: mcmcMs,
            },
            timeline: {
              llr: srt.llr as Float32Array,
              upper: srt.upper as number,
              lower: srt.lower as number,
              stoppedAt: (srt.stoppedAt as number | null | undefined) ?? null,
              crossing: srt.crossing as 'upper' | 'lower' | 'none',
              windowS: srt.windowS as number,
              windows: srt.windows as number,
              voxel: srt.voxel as number,
              alpha: srt.alpha as number,
            },
            rain: {
              tracks: rain.tracks as Float32Array,
              stride: rain.stride as number,
              generated: rain.generated as number,
              survivors: rain.survivors as number,
              ms: rainMs,
            },
            steps: recon.iterations,
            objective: recon.objective,
            peakZ: scan.maxZ,
            peakVoxel: scan.voxel,
            peakAlpha: scan.peakAlpha,
            lee: {
              peakZ: lee.peakZ as number,
              globalPAtPeak: lee.globalPAtPeak as number,
              toysAtOrAbovePeak: lee.toysAtOrAbovePeak as number,
              toys: lee.toys as number,
              maxToyZ: lee.maxToyZ as number,
              zAt3Sigma: lee.zAt3Sigma as number | null,
              toysAboveU0: lee.toysAboveU0 as number,
              meanEulerAtU0: lee.meanEulerAtU0 as number,
              eulerStderr: lee.eulerStderr as number,
              curve: lee.globalPValues as Float32Array,
              ms: leeMs,
            },
          });
        }
      } catch (error) {
        if (!live) return;
        setBusy(false);
        setState({
          status: 'failed',
          code: error instanceof TaskFailure ? error.code : 'bus',
          message: error instanceof Error ? error.message : String(error),
        });
      } finally {
        release();
      }
    })();
    return () => {
      live = false;
    };
    // A new toy count re-runs the calibration. Everything upstream shares a
    // content key, so the bus answers from cache and only the toys are computed.
  }, [exposure, leeToys, scene, bootstrapReplicates, sampleRuns]);

  // DESIGN and PSF are questions about the built operator rather than about the
  // reconstruction, so they run when their view opens and re-run only when one
  // of their own controls changes. Both are content addressed and cached.
  const systemKey = state.status === 'ok' ? state.systemKey : null;
  const cols = state.status === 'ok' ? state.cols : null;

  useEffect(() => {
    if (view !== 'design' || systemKey === null) return;
    let live = true;
    setDesignError(null);
    void (async () => {
      try {
        const started = performance.now();
        const { bus } = await compute();
        const payload = {
          sceneKey: systemKey,
          candidateCount: designCandidates,
          kappa: designKappa,
        };
        const outcome = await bus.submit({
          id: crypto.randomUUID(),
          kind: 'DESIGN',
          key: await contentKey('DESIGN', payload),
          priority: 1,
          payload,
        });
        if (!live) return;
        setDesign({
          utility: outcome.utility as Float32Array,
          greedyOrder: outcome.greedyOrder as number[],
          candidates: designCandidates,
          kappa: designKappa,
          ms: performance.now() - started,
        });
      } catch (error) {
        if (!live) return;
        setDesignError(error instanceof Error ? error.message : String(error));
      }
    })();
    return () => {
      live = false;
    };
  }, [view, systemKey, designCandidates, designKappa, compute]);

  useEffect(() => {
    if (view !== 'characterise' || systemKey === null) return;
    let live = true;
    setPsfError(null);
    void (async () => {
      try {
        const started = performance.now();
        const { bus } = await compute();
        const voxel = Math.min(Math.max(0, psfVoxel), Math.max(0, (cols ?? 1) - 1));
        const payload = { systemKey, voxel };
        const outcome = await bus.submit({
          id: crypto.randomUUID(),
          kind: 'PSF',
          key: await contentKey('PSF', payload),
          priority: 1,
          payload,
        });
        if (!live) return;
        setPsf({
          psf: outcome.psf as Float32Array,
          coverage: outcome.coverage as Float32Array,
          voxel,
          ms: performance.now() - started,
        });
      } catch (error) {
        if (!live) return;
        setPsfError(error instanceof Error ? error.message : String(error));
      }
    })();
    return () => {
      live = false;
    };
  }, [view, systemKey, psfVoxel, cols, compute]);

  const shown = state.status === 'ok' ? state : null;
  // While a chain is in flight the preview is the newest field there is, and
  // anything measured from the previous one is withheld rather than drawn beside
  // it. Once the chain commits, `shown` is the newer and the preview stops
  // mattering — it is never cleared, so a run that failed after `RECON` leaves
  // the density on screen with the error under it.
  const painted = busy ? preview : null;
  const density = painted?.density ?? shown?.density ?? null;
  const voxelWidth = painted?.width ?? shown?.grid ?? 1;
  const sigma = painted ? null : (sampled?.sigma ?? shown?.sigma ?? null);
  // The rate the page quotes is a measurement, so it carries the interval that
  // measurement has: 161 of 200 is 0.805, but only to about ±0.055.
  const interval = shown
    ? wilsonInterval(shown.lee.toysAtOrAbovePeak, shown.lee.toys)
    : null;

  return (
    <main className="shell">
      <a className="skip-link" href="#reconstruction">
        Skip to the reconstruction
      </a>
      <div className="scroll-progress" aria-hidden="true" />
      <header className="masthead">
        <div className="masthead-top">
          <p className="eyebrow">Muon tomography observatory</p>
          <ThemeToggle />
        </div>
        <div className="hero-grid">
          <div className="hero-copy">
            <h1>UMBRA</h1>
            <p className="lede">
              Build a pyramid, hide a chamber, place detectors — then do the inverse
              problem for real: reconstruct the density, decide whether the void
              exists, and choose where the next detector should go.
            </p>
            <nav className="links" aria-label="Project">
              <a href={THEME.links.docs}>Documentation</a>
              <a href={THEME.links.repo}>Source</a>
              <a href={THEME.links.wiki}>Wiki</a>
            </nav>
          </div>
          <MuonFigure className="hero-figure" />
        </div>
        <ul className="proof">
          <li>
            <strong>Rust → WebAssembly</strong>
            <span>The same core the CI gates run, in the tab</span>
          </li>
          <li>
            <strong>Ten stages, one protocol</strong>
            <span>Every figure above is a worker's typed array</span>
          </li>
          <li>
            <strong>No backend</strong>
            <span>Static files, no account, nothing to sign in to</span>
          </li>
        </ul>
      </header>

      <Observatory sceneJson={scene} exposure={exposure} onSceneChange={setScene} />

      <nav className="portfolio-tabs" aria-label="Views">
        {VIEWS.map((entry) => (
          <button
            key={entry.id}
            type="button"
            data-testid={`view-${entry.id}`}
            aria-pressed={view === entry.id}
            onClick={() => setView(entry.id)}
          >
            {entry.label}
          </button>
        ))}
      </nav>

      {view === 'instrument' ? (
      <section aria-labelledby="reconstruction">
        <h2 id="reconstruction">Reconstruction</h2>
        <DensityView
          density={density}
          z={painted ? null : (shown?.z ?? null)}
          sigma={sigma}
          sigmaUnconstrained={painted ? 0 : (shown?.sigmaUnconstrained ?? 0)}
          sigmaConverged={painted ? true : (shown?.sigmaConverged ?? true)}
          gridOrigin={grid.origin_m}
          gridH={grid.h_m}
          voidEllipse={
            !painted && shown?.mcmc.converged
              ? {
                  x: midpoint(shown.mcmc.centre, 0),
                  y: midpoint(shown.mcmc.centre, 1),
                  rx: midpoint(shown.mcmc.semi, 0),
                  ry: midpoint(shown.mcmc.semi, 1),
                }
              : null
          }
          width={voxelWidth}
          summary={
            painted
              ? `Reconstructed density on a ${painted.width} × ${painted.cols / painted.width} voxel grid, A2 after ${painted.steps} steps at ${formatExposure(painted.exposure)}. The scan, the error bars and the posterior are still running.`
              : shown
                ? `Reconstructed density on a ${shown.grid} × ${shown.cols / shown.grid} voxel grid, A2 after ${shown.steps} steps at ${formatExposure(exposure)}.`
                : 'Waiting for the reconstruction…'
          }
          scanSummary={
            painted
              ? 'Waiting for the scan of this reconstruction…'
              : shown
                ? `A6 score scan of the same data, Z peak ${shown.peakZ.toFixed(2)} at voxel ${shown.peakVoxel}. The panel is fixed at 0–5σ, so brightness is comparable across exposures; the default scene's own data is H0, and this null is the honest result.`
                : 'Waiting for the scan…'
          }
          globalP={painted ? null : (shown?.lee.curve ?? null)}
          leePeakZ={shown?.lee.peakZ ?? 0}
          leeToys={shown?.lee.toys ?? 0}
          leeMeanEuler={shown?.lee.meanEulerAtU0 ?? 0}
          leeEulerStderr={shown?.lee.eulerStderr ?? 0}
          leeU0={LEE_U0}
          leeMaxZ={shown?.lee.maxToyZ ?? 0}
        />
        {shown ? (
          <p
            className="detail"
            data-testid="bootstrap"
            data-replicates={shown.bootstrap.replicates}
            data-worst-ratio={shown.bootstrap.worstRatio}
          >
            {shown.bootstrap.replicates === 0
              ? 'The bars beside the density are the Laplace map: the curvature of the likelihood at the fit, which is a local Gaussian statement. '
              : `Refitting ${shown.bootstrap.replicates} Poisson draws of this fit's own λ̂ gives an empirical σ that differs from the Laplace map by up to ${shown.bootstrap.worstRatio.toFixed(1)}×, with a mean bias of ${shown.bootstrap.bias.toFixed(4)} g cm⁻³. Whether either interval covers the truth is a recorded measurement rather than a property of this page: A11's campaign says the bars are too narrow and the sampler is the fix. `}
            <span
              data-testid="sampled-posterior"
              data-coverage={SAMPLED_POSTERIOR.coverage}
              data-p50={SAMPLED_POSTERIOR.p50}
            >
              {`The exact posterior on this scene — HMC on the same potential, 3 datasets at the 6 000-trajectory budget — covers at ${(SAMPLED_POSTERIOR.coverage * 100).toFixed(1)}% [${(SAMPLED_POSTERIOR.low * 100).toFixed(1)}, ${(SAMPLED_POSTERIOR.high * 100).toFixed(1)}] and puts r's 16th/50th/84th percentiles at ${SAMPLED_POSTERIOR.p16.toFixed(3)} / ${SAMPLED_POSTERIOR.p50.toFixed(3)} / ${SAMPLED_POSTERIOR.p84.toFixed(3)}, where a Gaussian posterior would need 0.500 / 0.674 / 1.000. `}
            </span>
            {sampled ? (
              <span
                data-testid="sampled-map"
                data-seconds={sampled.seconds.toFixed(1)}
                data-samples={sampled.samples}
                data-frozen={sampled.frozen}
                data-reused={sampled.reused ? 'true' : 'false'}
              >
                {`The bars beside the density are that marginal: ${sampled.samples} draws per voxel from one chain, ${sampled.seconds.toFixed(1)} s on this machine${sampled.reused ? ' — kept from earlier in this session, so these counts do not pay for a second chain' : ''}${sampled.frozen > 0 ? `, and ${sampled.frozen} voxels that never moved, which are given no bar` : ''}. docs/calibration/posterior-l0.md records the row. `}
              </span>
            ) : (
              <span>
                {'The bars stay the local approximation: a chain that fits costs seconds per voxel field, and a short one is confidently wrong. '}
              </span>
            )}
            <button
              type="button"
              data-testid="posterior-sample"
              onClick={() => setSampleRuns((runs) => runs + 1)}
            >
              {sampled
                ? 'Sample again (about 12 s)'
                : 'Sample the exact posterior (about 12 s)'}
            </button>
            {shown.bootstrap.replicates === 0 ? (
              <button
                type="button"
                data-testid="bootstrap-measure"
                onClick={() => setBootstrapReplicates(BOOTSTRAP_REPLICATES)}
              >
                Refit {BOOTSTRAP_REPLICATES} Poisson draws
              </button>
            ) : null}
          </p>
        ) : null}
        {/* The tracks are geometry when the browser can draw it, and pixels when
            it cannot: the 2D panel is also the Suspense fallback while the chunk
            loads, so the sample is never missing from the page. */}
        {shown?.rain.tracks && shown.rain.tracks.length > 0 && webgl ? (
          <Suspense
            fallback={
              <RainView
                tracks={shown.rain.tracks}
                stride={shown.rain.stride}
                generated={shown.rain.generated}
                survivors={shown.rain.survivors}
                ms={shown.rain.ms}
                geometry={rainGeometry}
              />
            }
          >
            <Rain3D
              tracks={shown.rain.tracks}
              stride={shown.rain.stride}
              geometry={rainGeometry}
              generated={shown.rain.generated}
              survivors={shown.rain.survivors}
              ms={shown.rain.ms}
            />
          </Suspense>
        ) : (
          <RainView
            tracks={shown?.rain.tracks ?? null}
            stride={shown?.rain.stride ?? 9}
            generated={shown?.rain.generated ?? 0}
            survivors={shown?.rain.survivors ?? 0}
            ms={shown?.rain.ms ?? 0}
            geometry={rainGeometry}
            degraded={!webgl}
          />
        )}
        {shown ? <McmcCard mcmc={shown.mcmc} /> : null}
        {shown ? (
          <p
            className="detail"
            data-testid="lee"
            data-toys={shown.lee.toys}
            data-peak-z={shown.lee.peakZ}
            data-global-p={shown.lee.globalPAtPeak}
          >
            {shown.lee.toys === leeToys ? '' : `Recalibrating with ${leeToys} toys… `}
            Look-elsewhere: the scan's local peak of {shown.lee.peakZ.toFixed(2)}σ was
            matched or beaten by {shown.lee.toysAtOrAbovePeak} of {shown.lee.toys}{' '}
            background-only toys, so its global <em>p</em> is{' '}
            {shown.lee.globalPAtPeak.toFixed(3)}
            {interval ? ` ± ${interval.half.toFixed(3)} at 95%` : ''}, and{' '}
            {shown.lee.toys} toys cannot express anything below{' '}
            {emptyTail(shown.lee.toys).toFixed(4)} — a local significance says
            nothing about a search of {shown.cols} positions.{' '}
            {shown.lee.zAt3Sigma === null
              ? `No toy reached the ${LEE_U0}σ Euler anchor, so no extrapolated 3σ threshold is quoted.`
              : `Extrapolated from the ${shown.lee.toysAboveU0} toys above ${LEE_U0}σ (mean χ = ${shown.lee.meanEulerAtU0.toFixed(2)} ± ${shown.lee.eulerStderr.toFixed(2)}), a global 3σ would need ${shown.lee.zAt3Sigma.toFixed(2)}σ.`}{' '}
            The {shown.lee.toys} toys took {Math.round(shown.lee.ms)} ms here, round trip.
          </p>
        ) : null}
        {shown?.timeline.llr.length ? (
          <Timeline
            llr={shown.timeline.llr}
            upper={shown.timeline.upper}
            lower={shown.timeline.lower}
            stoppedAt={shown.timeline.stoppedAt}
            crossing={shown.timeline.crossing}
            windowS={shown.timeline.windowS}
            windows={shown.timeline.windows}
            voxel={shown.timeline.voxel}
            alpha={shown.timeline.alpha}
          />
        ) : null}
        {recordedVerdict ? (
          <p
            className="detail"
            data-testid="lee-record"
            data-verdict={recordedVerdict.verdict}
          >
            The campaign behind that number is not this page's:{' '}
            {recordedVerdict.toys.toLocaleString('en-US')} background-only toys through
            the same scan in CI give a global rate of{' '}
            {formatRate(recordedVerdict.rate)} (95% [{formatRate(recordedVerdict.low)},{' '}
            {formatRate(recordedVerdict.high)}]) against nominal{' '}
            {formatRate(NOMINAL_3_SIGMA)} ± 20%
            {recordedVerdict.threshold === null
              ? ''
              : `, so a global 3σ sits at ${recordedVerdict.threshold.toFixed(2)}σ there`}
            : <strong>{recordedVerdict.verdict.toLowerCase()}</strong>
            {recordedVerdict.verdict === 'UNDECIDED'
              ? ' — the interval straddles the band, so that sample does not decide the criterion yet.'
              : ` — the interval sits ${recordedVerdict.verdict === 'PASS' ? 'inside' : 'outside'} the band.`}{' '}
            <code>docs/calibration/recorded-verdict.txt</code> holds the line this quotes.
          </p>
        ) : null}
        {recordedVerdicts.length > 0 ? (
          <table className="detail" data-testid="lee-records">
            <caption>
              The M3 rate criterion, one row per search space. A plane and a volume
              are different searches, so each is decided — or not — by its own
              campaign; the last column is what that campaign says it would still
              need, which is why the volume is not simply "more toys than the
              plane".
            </caption>
            <thead>
              <tr>
                <th scope="col">Search</th>
                <th scope="col">Toys</th>
                <th scope="col">Rate at 3σ (95%)</th>
                <th scope="col">To decide</th>
                <th scope="col">Verdict</th>
              </tr>
            </thead>
            <tbody>
              {recordedVerdicts.map((entry) => (
                <tr key={entry.dim} data-testid={`lee-record-${entry.dim}d`}>
                  <td>
                    {entry.dim === 2
                      ? 'plane (2-D)'
                      : entry.dim === 3
                        ? 'volume (3-D)'
                        : `${entry.dim}-D`}
                  </td>
                  <td>{entry.toys.toLocaleString('en-US')}</td>
                  <td>
                    {formatRate(entry.rate)} [{formatRate(entry.low)},{' '}
                    {formatRate(entry.high)}]
                  </td>
                  <td>
                    {entry.needs === null
                      ? 'no sample size — the rate is outside the band'
                      : entry.needs <= entry.toys
                        ? 'decided by this sample'
                        : `~${entry.needs.toLocaleString('en-US')} toys`}
                  </td>
                  <td>{entry.verdict}</td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : null}
        <label className="toys">
          <span>Look-elsewhere toys</span>
          <select
            data-testid="toys"
            value={leeToys}
            onChange={(event) => setLeeToys(Number(event.target.value))}
          >
            {TOY_CHOICES.map((count) => (
              <option key={count} value={count}>
                {count}
              </option>
            ))}
          </select>
          <output data-testid="toys-ms">
            {shown && shown.lee.toys === leeToys ? `${Math.round(shown.lee.ms)} ms` : '…'}
          </output>
        </label>
        <label className="exposure">
          <span>Exposure</span>
          <input
            type="range"
            min={MIN_EXPOSURE}
            max={MAX_EXPOSURE}
            step={EXPOSURE_STEP}
            value={requested}
            onChange={(event) => setRequested(Number(event.target.value))}
          />
          <output>{formatExposure(requested)}</output>
        </label>
        <p className="detail">
          {requested === exposure
            ? 'More exposure is more counts, and a sharper image. The operator and λ keep their content keys across a change; only the counts, the density and the scan are recomputed.'
            : 'Recomputing at the new exposure…'}
        </p>
      </section>
      ) : null}

      {view === 'detect' ? (
        <DetectView
          claim={
            shown
              ? {
                  peakZ: shown.lee.peakZ,
                  globalPAtPeak: shown.lee.globalPAtPeak,
                  intervalHalf: interval ? interval.half : null,
                  toysAtOrAbovePeak: shown.lee.toysAtOrAbovePeak,
                  toys: shown.lee.toys,
                  zAt3Sigma: shown.lee.zAt3Sigma,
                  toysAboveU0: shown.lee.toysAboveU0,
                  meanEulerAtU0: shown.lee.meanEulerAtU0,
                  eulerStderr: shown.lee.eulerStderr,
                  maxToyZ: shown.lee.maxToyZ,
                  curve: shown.lee.curve,
                  u0: LEE_U0,
                }
              : null
          }
        />
      ) : null}

      {view === 'design' ? (
        <DesignView
          result={design}
          candidates={designCandidates}
          kappa={designKappa}
          onCandidates={setDesignCandidates}
          onKappa={setDesignKappa}
          error={designError}
        />
      ) : null}

      {view === 'characterise' ? (
        <CharacteriseView
          grid={shown?.grid ?? 1}
          cols={shown?.cols ?? 1}
          voxel={psfVoxel}
          onVoxel={setPsfVoxel}
          result={psf}
          error={psfError}
          mcmc={shown?.mcmc ?? null}
        />
      ) : null}

      {view === 'posterior' ? (
        <PosteriorView
          grid={shown?.grid ?? 1}
          chain={shown?.mcmc.chain ?? null}
          converged={shown?.mcmc.converged ?? false}
          maps={
            sampled
              ? {
                  sigma: sampled.sigma,
                  lower: sampled.lower,
                  upper: sampled.upper,
                  frozen: sampled.frozen,
                  samples: sampled.samples,
                  seconds: sampled.seconds,
                  reused: sampled.reused,
                }
              : null
          }
          onSample={() => setSampleRuns((runs) => runs + 1)}
        />
      ) : null}

      <section aria-labelledby="compute">
        <h2 id="compute">Compute</h2>
        <p role="status" data-testid="build-status">
          {describe(state, cache)}
        </p>
        <p
          className="detail"
          data-testid="module"
          data-module={state.status === 'ok' ? (state.module ?? 'unknown') : 'unknown'}
        >
          {state.status === 'ok'
            ? state.module === 'simd'
              ? 'WASM module: SIMD (simd128), selected because this browser validated the probe.'
              : state.module === 'scalar'
                ? 'WASM module: scalar fallback, selected because this browser refused the SIMD probe.'
                : 'WASM module: the worker did not report which build it loaded.'
            : 'WASM module: loading…'}
        </p>
        <p>
          The first five stages run in a Web Worker against the Rust core
          compiled to WebAssembly, through the same <code>ComputeBus</code> every
          later stage will use. The operator stays in the worker; λ, the counts
          and the reconstructed density are transferred back as typed arrays
          rather than serialised.
        </p>
      </section>

      <section aria-labelledby="status">
        <h2 id="status">Pipeline</h2>
        <p>
          The stages below share one protocol. Every stage runs on this page
          except <code>LOAD_TABLES</code>, which answers with a coded
          “unimplemented” rather than a plausible number: <code>DESIGN</code> and{' '}
          <code>PSF</code> run in the Design and Characterise views. Every figure
          above is drawn from typed arrays the worker transferred: the
          reconstruction, the scan's <code>Z</code> beside it, the sequential
          trace's ratio as one array, the utility map and the voxel response.
        </p>
        <ol className="stages">
          {PIPELINE_STAGES.map((stage) => (
            <li key={stage.kind}>
              <span className="kind">{stage.kind}</span>
              <span className="detail">{stage.detail}</span>
            </li>
          ))}
        </ol>
      </section>

      <footer>
        <p>
          Spec: <code>source/UMBRA_DESIGN_SPEC.md</code>. Docs:{' '}
          <code>docs/ARCHITECTURE.md</code>, <code>docs/ROADMAP.md</code>.
        </p>
        <p>
          Everything on this page runs in your browser: the same build is the
          static site, with no account and no backend. Read the{' '}
          <a href={THEME.links.docs}>documentation</a>, the{' '}
          <a href={THEME.links.wiki}>wiki</a>, or the{' '}
          <a href={THEME.links.repo}>source</a>. MIT licensed.
        </p>
      </footer>
    </main>
  );
}
