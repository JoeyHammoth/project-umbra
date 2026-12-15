import assert from 'node:assert/strict';
import { test } from 'node:test';

import { coreFault, handleTask } from './handler.ts';
import type { ComputeCore } from './handler.ts';
import type { PayloadOf, TaskEvent, TaskKind, TaskRequest } from './protocol.ts';

const request = <K extends TaskKind>(
  kind: K,
  payload: PayloadOf<K>,
  key = 'content-key',
): TaskRequest<K> => ({ id: 'task-1', kind, key, priority: 0, payload });

type ResultEvent<T> = { result: T; transfer?: ArrayBuffer[] };
type ErrorEvent = { code: string; message: string };

const asResult = <T>(event: TaskEvent): ResultEvent<T> => {
  assert.equal(event.type, 'result', `expected a result, got ${event.type}`);
  return event as unknown as ResultEvent<T>;
};

const asError = (event: TaskEvent): ErrorEvent => {
  assert.equal(event.type, 'error', `expected an error, got ${event.type}`);
  return event as unknown as ErrorEvent;
};

/** Records what it was asked for, so the handler's routing is observable. */
class FakeCore implements ComputeCore {
  readonly calls: string[] = [];
  lambda = new Float32Array([1.5, 2.5, 3.5]);
  counts = new Uint32Array([7, 8, 9]);
  density = new Float32Array([2.65, 2.65]);
  zMap = new Float32Array([0.5, 4.25]);
  alphaMap = new Float32Array([0.1, 0.31]);
  reconObjective: number | undefined = -123.5;
  failure: unknown = null;
  eventTracks = new Float32Array(9 * 3);
  eventCounts = new Uint32Array([2, 1]);
  srtLlr = new Float32Array([0, -0.4, -0.9, -3.1]);
  srtStopped: number | undefined = 3;
  srtCrossing = 'lower';

  sprt(countsKey: string, scalesVoxels: number[], windows: number) {
    this.throwIfFailing();
    this.calls.push(`sprt ${countsKey} ${scalesVoxels.join(',')} ${windows}`);
    return {
      llr: this.srtLlr,
      upper: 15.09,
      lower: -2.87,
      stoppedAt: this.srtStopped,
      crossing: this.srtCrossing,
      windowS: 150,
      windows: 4,
      voxel: 529,
      alpha: 0.83,
    };
  }

  designUtility = new Float32Array([0.2, 0.5, 0.1]);
  designOrder = new Uint32Array([1, 0, 2]);

  design(sceneKey: string, candidateCount: number, kappa: number) {
    this.throwIfFailing();
    this.calls.push(`design ${sceneKey} ${candidateCount} ${kappa}`);
    return { utility: this.designUtility, greedyOrder: this.designOrder };
  }

  psfMap = new Float32Array([0, 1, 0]);
  coverageRose = new Float32Array([0.1, 0.2, 0.5, 0.3, 0.4, 0.5]);

  psf(systemKey: string, voxel: number) {
    this.throwIfFailing();
    this.calls.push(`psf ${systemKey} ${voxel}`);
    return { psf: this.psfMap, coverage: this.coverageRose };
  }

  eventMc(systemKey: string, seed: bigint, tracks: number) {
    this.throwIfFailing();
    this.calls.push(`event-mc ${systemKey} ${seed} ${tracks}`);
    return {
      tracks: this.eventTracks,
      counts: this.eventCounts,
      stride: 9,
      generated: tracks,
      survivors: 3,
    };
  }

  buildSystem(systemKey: string, sceneJson: string) {
    this.throwIfFailing();
    this.calls.push(`build ${systemKey} ${sceneJson}`);
    return {
      systemKey,
      rows: 4,
      cols: 9,
      nnz: 12,
      // A pair, because that is what `Results.BUILD_SYSTEM` promises: the wasm
      // getter's Uint32Array is flattened by the handler, not passed through.
      grid: [3, 3] as [number, number],
    };
  }

  sceneDensity(systemKey: string): Float32Array {
    this.throwIfFailing();
    this.calls.push(`scene-density ${systemKey}`);
    return this.density;
  }

  expected(
    systemKey: string,
    expectedKey: string,
    density: Float32Array,
    level?: string,
  ) {
    this.throwIfFailing();
    this.calls.push(`expected ${systemKey} ${expectedKey} ${density.length} ${level ?? '-'}`);
    return this.lambda;
  }

  simulate(countsKey: string, expectedKey: string, seed: bigint, exposureSeconds: number) {
    this.throwIfFailing();
    this.calls.push(`simulate ${countsKey} ${expectedKey} ${seed} ${exposureSeconds}`);
    return this.counts;
  }

  recon(
    countsKey: string,
    solver: string,
    paramNames: string[],
    paramValues: number[],
    iterations: number,
  ) {
    this.throwIfFailing();
    const params = paramNames.map((name, index) => `${name}=${paramValues[index]}`).join(',');
    this.calls.push(`recon ${countsKey} ${solver} ${params} ${iterations}`);
    return { density: this.density, iterations, objective: this.reconObjective };
  }

  mcmcSamples = new Float32Array([0.1, 0.2, 0.0, 0.5, 0.5, 1.0, 0.0, 0.0, 0.0]);

  mcmc(
    countsKey: string,
    centre: Float32Array,
    semi: Float32Array,
    walkers: number,
    steps: number,
  ) {
    this.throwIfFailing();
    this.calls.push(
      `mcmc ${countsKey} ${centre.length} ${semi.length} ${walkers} ${steps}`,
    );
    return {
      samples: this.mcmcSamples,
      centre: new Float32Array([0.0, 0.1, 0.0, 0.1, 0.0, 0.0]),
      semi: new Float32Array([0.4, 0.5, 0.4, 0.5, 1.0, 1.0]),
      rHat: 1.0,
      tau: 3.0,
      acceptance: 0.3,
      converged: true,
      logEvidence: -12.5,
      logBayesFactor: 4.5,
    };
  }

  sigmaMap = new Float32Array([0.11, Number.NaN]);
  bootstrapSigmaMap = new Float32Array([0.33, 0.44]);
  bootstrapLowerMap = new Float32Array([0.91, 0.92]);
  bootstrapUpperMap = new Float32Array([1.21, 1.32]);

  uncertaintyAt(
    countsKey: string,
    solver: string,
    replicates: number,
    density: Float32Array,
    iterations: number,
  ) {
    this.throwIfFailing();
    this.calls.push(
      `uncertaintyAt ${countsKey} ${solver} ${replicates} ${density.length} ${iterations}`,
    );
    return this.bars(replicates);
  }

  posteriorSigmaMap = new Float32Array([0.11, 0.12]);
  posteriorLowerMap = new Float32Array([0.05, 0.06]);
  posteriorUpperMap = new Float32Array([0.17, 0.18]);

  posterior(
    countsKey: string,
    steps: number,
    leapfrogs: number,
    warmup: number,
    thin: number,
  ) {
    this.throwIfFailing();
    this.calls.push(`posterior ${countsKey} ${steps} ${leapfrogs} ${warmup} ${thin}`);
    return {
      sigma: this.posteriorSigmaMap,
      lower: this.posteriorLowerMap,
      upper: this.posteriorUpperMap,
      frozen: 0,
      trajectories: steps,
      samples: Math.floor(steps / thin),
    };
  }

  uncertainty(countsKey: string, solver: string, replicates = 0) {
    this.throwIfFailing();
    this.calls.push(`uncertainty ${countsKey} ${solver} ${replicates}`);
    return this.bars(replicates);
  }

  private bars(replicates: number) {
    return {
      sigma: this.sigmaMap,
      unconstrained: 1,
      converged: true,
      bootstrapSigma: replicates > 0 ? this.bootstrapSigmaMap : undefined,
      bootstrapLower: replicates > 0 ? this.bootstrapLowerMap : undefined,
      bootstrapUpper: replicates > 0 ? this.bootstrapUpperMap : undefined,
      bootstrapReplicates: replicates,
      bootstrapMsPerReplicate: replicates > 0 ? 12.5 : -1,
      bootstrapBias: 0.02,
      bootstrapWorstRatio: 3.1,
    };
  }

  scan(countsKey: string, scalesVoxels: number[], profileNuisances: boolean) {
    this.throwIfFailing();
    this.calls.push(`scan ${countsKey} ${scalesVoxels.join(',')} ${profileNuisances}`);
    return {
      z: this.zMap,
      alphaHat: this.alphaMap,
      maxZ: 4.25,
      voxel: 190,
      peakAlpha: 0.31,
      peakP: 1.07e-5,
      setupMs: 1.5,
      correlateMs: 2.5,
    };
  }

  leeCurve = new Float32Array([0.5, 0.25, 0.1]);

  leeCalib(countsKey: string, scalesVoxels: number[], toys: number, u0: number) {
    this.throwIfFailing();
    this.calls.push(`lee ${countsKey} ${scalesVoxels.join(',')} ${toys} ${u0}`);
    return {
      globalPValues: this.leeCurve,
      peakZ: 4.25,
      globalPAtPeak: 0.1,
      toysAtOrAbovePeak: 10,
      toys,
      maxToyZ: 4.9,
      zAt3Sigma: 4.75,
      toysAboveU0: 30,
      meanEulerAtU0: 8.125,
      eulerStderr: 0.42,
    };
  }

  private throwIfFailing() {
    if (this.failure !== null) throw this.failure;
  }
}

test('build system returns the operator shape and has nothing to transfer', () => {
  const core = new FakeCore();
  const event = handleTask(core, request('BUILD_SYSTEM', { sceneJson: '{"id":"x"}' }));

  const { result, transfer } = asResult<{
    systemKey: string;
    rows: number;
    cols: number;
    nnz: number;
    grid: [number, number];
  }>(event);
  assert.deepEqual(result, {
    systemKey: 'content-key',
    rows: 4,
    cols: 9,
    nnz: 12,
    grid: [3, 3],
  });
  assert.equal(transfer, undefined, 'no bulk data, so no transfer list');
  assert.deepEqual(
    Object.keys(result).sort(),
    ['cols', 'grid', 'nnz', 'rows', 'systemKey'],
    'a plain object: a wasm class posts as {} because its fields are prototype getters',
  );
  assert.ok(Array.isArray(result.grid), 'the axis pair is a plain array, not a typed one');
  assert.deepEqual(core.calls, ['build content-key {"id":"x"}']);
});

test('BUILD_SYSTEM reports which wasm module the worker loaded', () => {
  const core = new FakeCore();
  const event = handleTask(core, request('BUILD_SYSTEM', { sceneJson: '{}' }), {
    module: 'scalar',
  });

  const { result } = asResult<{ module?: string }>(event);
  assert.equal(result.module, 'scalar', 'the probe choice crosses the boundary');
});

test('expected hands back the very buffer the worker allocated', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('EXPECTED', {
      systemKey: 'sys',
      density: new Float32Array([2.65, 2.65]),
      level: 'L1',
    }),
  );

  const { result, transfer } = asResult<{ lambda: Float32Array }>(event);
  assert.equal(result.lambda, core.lambda, 'the array is not rebuilt');
  assert.deepEqual([...result.lambda], [1.5, 2.5, 3.5]);
  assert.equal(transfer?.length, 1, 'exactly one buffer moves');
  assert.equal(transfer?.[0], result.lambda.buffer, 'the transfer list names that buffer');
  assert.deepEqual(core.calls, ['expected sys content-key 2 L1']);
});

test('expected without a density evaluates the scene the worker already built', () => {
  const core = new FakeCore();
  const event = handleTask(core, request('EXPECTED', { systemKey: 'sys', level: 'L1' }));

  const { result, transfer } = asResult<{ lambda: Float32Array }>(event);
  assert.equal(result.lambda, core.lambda);
  assert.equal(transfer?.[0], result.lambda.buffer);
  assert.deepEqual(
    core.calls,
    ['scene-density sys', 'expected sys content-key 2 L1'],
    'the scene field is fetched, then evaluated',
  );
});

test('a density view that is not a Float32Array is reinterpreted, not copied', () => {
  const core = new FakeCore();
  const bytes = new Float32Array([2.65, 1.5]).buffer;
  handleTask(
    core,
    request('EXPECTED', {
      systemKey: 'sys',
      density: new DataView(bytes),
      level: 'L1',
    }),
  );
  assert.deepEqual(core.calls, ['expected sys content-key 2 L1']);
});

test('simulate transfers its counts and passes the seed as a BigInt', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('SIMULATE', { expectedKey: 'exp', seed: '18446744073709551615', exposureSeconds: 60 }),
  );

  const { result, transfer } = asResult<{ counts: Uint32Array }>(event);
  assert.equal(result.counts, core.counts);
  assert.equal(transfer?.[0], result.counts.buffer);
  assert.deepEqual(
    core.calls,
    ['simulate content-key exp 18446744073709551615 60'],
    'the counts carry their own key so RECON can name them',
  );
});

test('a task that lost its content key is a coded error, not a TypeError', () => {
  const core = new FakeCore();
  const event = handleTask(core, { ...request('BUILD_SYSTEM', { sceneJson: '{}' }), key: '' });

  const { code, message } = asError(event);
  assert.equal(code, 'request');
  assert.match(message, /content key/);
  assert.deepEqual(core.calls, [], 'nothing reaches the core unnamed');
});

test('recon transfers the density it reconstructed and reports its objective', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('RECON', {
      countsKey: 'counts-key',
      solver: 'a2-poisson-map',
      params: { beta: 1e3, memory: 8 },
      iterations: 12,
    }),
  );

  const { result, transfer } = asResult<{
    density: Float32Array;
    iterations: number;
    objective: number | null;
  }>(event);
  assert.equal(result.density, core.density, 'the array is handed over, not rebuilt');
  assert.equal(transfer?.[0], result.density.buffer, 'the transfer list names that buffer');
  assert.equal(result.iterations, 12);
  assert.equal(result.objective, -123.5);
  assert.deepEqual(core.calls, ['recon counts-key a2-poisson-map beta=1000,memory=8 12']);
});

test('mcmc flattens the prior into arrays and transfers the posterior samples', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('MCMC', {
      countsKey: 'counts-key',
      prior: {
        centre: [
          { min: -6, max: 6 },
          { min: -2, max: 2 },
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
      steps: 100,
    }),
  );

  const { result, transfer } = asResult<{ samples: Float32Array; rHat: number }>(event);
  assert.equal(result.samples, core.mcmcSamples, 'samples are handed over, not copied');
  assert.equal(transfer?.[0], result.samples.buffer, 'the transfer list names that buffer');
  assert.equal(result.rHat, 1.0);
  const withEvidence = result as unknown as {
    logEvidence: number | null;
    logBayesFactor: number | null;
  };
  assert.equal(withEvidence.logEvidence, -12.5);
  assert.equal(withEvidence.logBayesFactor, 4.5);
  assert.deepEqual(core.calls, ['mcmc counts-key 6 6 20 100']);
});

test('uncertainty transfers the sigma map and says which voxels it cannot constrain', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('UNCERTAINTY', { countsKey: 'counts-key', solver: 'a2-poisson-map' }),
  );

  const { result, transfer } = asResult<{
    sigma: Float32Array;
    unconstrained: number;
    converged: boolean;
  }>(event);
  assert.equal(result.sigma, core.sigmaMap, 'the map is handed over, not copied');
  assert.equal(transfer?.[0], result.sigma.buffer, 'the transfer list names that buffer');
  assert.equal(result.unconstrained, 1);
  assert.equal(result.converged, true);
  assert.ok(Number.isNaN(result.sigma[1]), 'an unconstrained voxel stays NaN');
  assert.deepEqual(core.calls, ['uncertainty counts-key a2-poisson-map 0']);
});

test('a bootstrap transfers three more maps and never as JSON', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('UNCERTAINTY', {
      countsKey: 'counts-key',
      solver: 'a2-poisson-map',
      replicates: 16,
    }),
  );

  const { result, transfer } = asResult<{
    sigma: Float32Array;
    bootstrapSigma?: Float32Array;
    bootstrapLower?: Float32Array;
    bootstrapUpper?: Float32Array;
    bootstrapReplicates?: number;
    bootstrapBias?: number;
    bootstrapWorstRatio?: number;
  }>(event);
  assert.equal(result.bootstrapSigma, core.bootstrapSigmaMap, 'handed over, not copied');
  assert.equal(result.bootstrapLower, core.bootstrapLowerMap);
  assert.equal(result.bootstrapUpper, core.bootstrapUpperMap);
  assert.equal(result.bootstrapReplicates, 16);
  assert.equal(result.bootstrapBias, 0.02);
  assert.equal(result.bootstrapWorstRatio, 3.1);
  assert.deepEqual(
    transfer?.map((buffer) => buffer.byteLength),
    [
      core.sigmaMap.byteLength,
      core.bootstrapSigmaMap.byteLength,
      core.bootstrapLowerMap.byteLength,
      core.bootstrapUpperMap.byteLength,
    ],
    'every map is in the transfer list',
  );
  assert.deepEqual(core.calls, ['uncertainty counts-key a2-poisson-map 16']);
});

test('the sampled map transfers its interval with the sigma, not as JSON', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('POSTERIOR', {
      countsKey: 'counts-key',
      steps: 6000,
      leapfrogs: 12,
      warmup: 1000,
      thin: 3,
    }),
  );

  const { result, transfer } = asResult<{
    sigma: Float32Array;
    lower: Float32Array;
    upper: Float32Array;
    frozen: number;
    trajectories: number;
    samples: number;
  }>(event);
  assert.equal(result.sigma, core.posteriorSigmaMap, 'the map is handed over, not copied');
  assert.equal(result.lower, core.posteriorLowerMap);
  assert.equal(result.upper, core.posteriorUpperMap);
  assert.equal(result.frozen, 0);
  assert.equal(result.trajectories, 6000);
  assert.equal(result.samples, 2000);
  assert.deepEqual(
    transfer?.map((buffer) => buffer.byteLength),
    [
      core.posteriorSigmaMap.byteLength,
      core.posteriorLowerMap.byteLength,
      core.posteriorUpperMap.byteLength,
    ],
    'every map is in the transfer list',
  );
  assert.deepEqual(core.calls, ['posterior counts-key 6000 12 1000 3']);
});

test('a field carried with the request takes the self-contained path', () => {
  const core = new FakeCore();
  const density = new Float32Array([2.65, 2.65, 2.65]);
  const event = handleTask(
    core,
    request('UNCERTAINTY', {
      countsKey: 'counts-key',
      solver: 'a2-poisson-map',
      replicates: 4,
      density,
      iterations: 20,
    }),
  );

  asResult(event);
  assert.deepEqual(core.calls, ['uncertaintyAt counts-key a2-poisson-map 4 3 20']);
});

test('a solver with no objective reports null rather than a missing field', () => {
  const core = new FakeCore();
  core.reconObjective = undefined;
  const event = handleTask(
    core,
    request('RECON', {
      countsKey: 'counts-key',
      solver: 'a1-transmission-em',
      params: {},
      iterations: 3,
    }),
  );
  const { result } = asResult<{ objective: number | null }>(event);
  assert.equal(result.objective, null);
});

test('scan transfers the field and the amplitude map, and reports the peak', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('SCAN', { countsKey: 'counts-key', scalesVoxels: [1, 2], profileNuisances: false }),
  );

  const { result, transfer } = asResult<{
    z: Float32Array;
    alphaHat: Float32Array;
    maxZ: number;
    voxel: number;
    peakAlpha: number;
    peakP: number;
    setupMs: number;
    correlateMs: number;
  }>(event);
  assert.equal(result.z, core.zMap, 'the field is handed over, not rebuilt');
  assert.equal(result.alphaHat, core.alphaMap);
  assert.deepEqual(
    transfer,
    [core.zMap.buffer, core.alphaMap.buffer],
    'both fields move, and the list names their own buffers',
  );
  assert.equal(result.maxZ, 4.25);
  assert.equal(result.voxel, 190);
  assert.equal(result.peakAlpha, 0.31);
  assert.equal(result.peakP, 1.07e-5);
  assert.equal(result.setupMs, 1.5);
  assert.equal(result.correlateMs, 2.5);
  assert.deepEqual(core.calls, ['scan counts-key 1,2 false']);
});

test('the look-elsewhere calibration transfers its curve and keeps the scan it corrects', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('LEE_CALIB', { countsKey: 'counts-key', scalesVoxels: [1, 2], toys: 200, u0: 2.5 }),
  );

  const { result, transfer } = asResult<{
    globalPValues: Float32Array;
    peakZ: number;
    globalPAtPeak: number;
    toysAtOrAbovePeak: number;
    toys: number;
    maxToyZ: number;
    zAt3Sigma: number | null;
    toysAboveU0: number;
    meanEulerAtU0: number;
    eulerStderr: number;
  }>(event);
  assert.equal(result.globalPValues, core.leeCurve, 'the curve is handed over, not rebuilt');
  assert.deepEqual(
    transfer,
    [core.leeCurve.buffer],
    'the list names the curve’s own buffer',
  );
  assert.equal(result.peakZ, 4.25);
  assert.equal(result.globalPAtPeak, 0.1);
  assert.equal(result.toysAtOrAbovePeak, 10);
  assert.equal(result.toys, 200);
  assert.equal(result.maxToyZ, 4.9);
  assert.equal(result.zAt3Sigma, 4.75);
  assert.equal(result.toysAboveU0, 30);
  assert.equal(
    result.meanEulerAtU0,
    8.125,
    'the Euler anchor crosses too: the page draws the model it normalises',
  );
  assert.equal(
    result.eulerStderr,
    0.42,
    'and its width: a model drawn without one claims a normalisation the toys did not measure',
  );
  assert.deepEqual(core.calls, ['lee counts-key 1,2 200 2.5']);
});

test('a stage still without an entry point is an error event, not a thrown exception', () => {
  const core = new FakeCore();
  const event = handleTask(core, request('LOAD_TABLES', { tableVersion: 'v1' }));

  const { code, message } = asError(event);
  assert.equal(code, 'unimplemented');
  assert.match(message, /LOAD_TABLES/);
  assert.deepEqual(core.calls, [], 'the core is never called');
});

test('DESIGN transfers its utility map and flattens the wasm greedy order', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('DESIGN', { sceneKey: 'scene-key', candidateCount: 3, kappa: 1e5 }),
  );

  const { result, transfer } = asResult<{
    utility: Float32Array;
    greedyOrder: number[];
  }>(event);
  assert.equal(result.utility, core.designUtility, 'the map crosses by reference, not as JSON');
  assert.deepEqual(transfer, [core.designUtility.buffer], 'the list names the map’s own buffer');
  assert.deepEqual(result.greedyOrder, [1, 0, 2], 'the Uint32Array arrives as a plain order');
  assert.ok(Array.isArray(result.greedyOrder), 'not a typed-array view');
  assert.deepEqual(core.calls, ['design scene-key 3 100000']);
});

test('PSF transfers the response and its coverage rose', () => {
  const core = new FakeCore();
  const event = handleTask(core, request('PSF', { systemKey: 'scene', voxel: 12 }));

  const { result, transfer } = asResult<{
    psf: Float32Array;
    coverage: Float32Array;
  }>(event);
  assert.equal(result.psf, core.psfMap, 'the psf is handed over, not rebuilt');
  assert.equal(result.coverage, core.coverageRose, 'the rose is handed over too');
  assert.deepEqual(
    transfer,
    [core.psfMap.buffer, core.coverageRose.buffer],
    'both buffers travel, not copies',
  );
  assert.deepEqual(core.calls, ['psf scene 12']);
});

test('SPRT transfers the trace and reports the boundary it reached', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('SPRT', { countsKey: 'counts-key', scalesVoxels: [1, 2], windows: 4 }),
  );

  const { result, transfer } = asResult<{
    llr: Float32Array;
    upper: number;
    lower: number;
    stoppedAt: number | null;
    crossing: string;
    windows: number;
    voxel: number;
    alpha: number;
  }>(event);
  assert.equal(result.llr, core.srtLlr, 'the trace crosses by reference, not as JSON');
  assert.deepEqual(transfer, [core.srtLlr.buffer], 'its buffer travels, not a copy');
  assert.equal(result.stoppedAt, 3, 'the crossing window');
  assert.equal(result.crossing, 'lower');
  assert.ok(result.upper > result.lower, 'the band has an inside');
  assert.equal(result.voxel, 529, 'the trace names the peak it is about');
  assert.equal(result.alpha, 0.83);
  assert.deepEqual(core.calls, ['sprt counts-key 1,2 4']);
});

test('an undecided SPRT stream crosses as null, not as window zero', () => {
  const core = new FakeCore();
  core.srtStopped = undefined;
  core.srtCrossing = 'none';
  const event = handleTask(
    core,
    request('SPRT', { countsKey: 'counts', scalesVoxels: [1], windows: 4 }),
  );

  const { result } = asResult<{ stoppedAt: number | null; crossing: string }>(event);
  // A wasm `Option<u32>` getter is absent rather than null. Reading it as zero
  // would report a decision at the first window, which is the mistake the
  // sequential test exists to avoid.
  assert.equal(result.stoppedAt, null);
  assert.equal(result.crossing, 'none');
});

test('a crossing the protocol does not name is an error, not a drawn boundary', () => {
  const core = new FakeCore();
  core.srtCrossing = 'sideways';
  const event = handleTask(
    core,
    request('SPRT', { countsKey: 'counts', scalesVoxels: [1], windows: 4 }),
  );

  const { code, message } = asError(event);
  assert.equal(code, 'compute');
  assert.match(message, /sideways/);
});

test('EVENT_MC transfers the packed tracks and their histogram', () => {
  const core = new FakeCore();
  const event = handleTask(
    core,
    request('EVENT_MC', { sceneKey: 'scene', seed: '7', tracks: 64 }),
  );

  const { result, transfer } = asResult<{
    tracks: Float32Array;
    counts: Uint32Array;
    stride: number;
    generated: number;
    survivors: number;
  }>(event);
  assert.equal(result.tracks, core.eventTracks, 'the buffer is handed over, not rebuilt');
  assert.equal(result.counts, core.eventCounts);
  assert.equal(result.stride, 9, 'the renderer reads the stride rather than assuming it');
  assert.equal(result.generated, 64, 'draws, not survivors');
  assert.equal(result.survivors, 3);
  assert.deepEqual(
    transfer,
    [core.eventTracks.buffer, core.eventCounts.buffer],
    'both buffers travel by reference',
  );
  assert.deepEqual(core.calls, ['event-mc scene 7 64']);
});

test('a core fault becomes a coded error event with its message intact', () => {
  const core = new FakeCore();
  core.failure = new Error('density: density has 3 values but the grid has 1024 voxels');
  const event = handleTask(
    core,
    request('EXPECTED', {
      systemKey: 'sys',
      density: new Float32Array([1, 2, 3]),
      level: 'L1',
    }),
  );

  const { code, message } = asError(event);
  assert.equal(code, 'density');
  assert.equal(message, 'density has 3 values but the grid has 1024 voxels');
});

test('a message without a code prefix keeps its wording under a generic code', () => {
  const core = new FakeCore();
  core.failure = new Error('cannot read properties of undefined (reading buffer)');
  const event = handleTask(
    core,
    request('SIMULATE', { expectedKey: 'exp', seed: '1', exposureSeconds: 1 }),
  );

  const { code, message } = asError(event);
  assert.equal(code, 'compute');
  assert.equal(message, 'cannot read properties of undefined (reading buffer)');
});

test('a message that merely contains a colon is not mistaken for a code', () => {
  const fault = coreFault(new Error('scene.detectors[0].bins: need at least one bin'));
  assert.equal(fault.code, 'compute');
  assert.equal(fault.message, 'scene.detectors[0].bins: need at least one bin');

  const coded = coreFault(new Error('scene: scene.units.density: only `g/cm3` is supported'));
  assert.equal(coded.code, 'scene');
  assert.equal(coded.message, 'scene.units.density: only `g/cm3` is supported');
});
