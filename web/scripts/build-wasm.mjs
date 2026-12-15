/**
 * Builds the compute core for the browser and generates its JS bindings.
 *
 * Two modules are emitted: one with `simd128` enabled and one with it disabled.
 * The worker probes `WebAssembly.validate` on a small SIMD module and loads the
 * matching pair, so a browser without SIMD still runs the core. `cargo build
 * --target wasm32-unknown-unknown` produces a `.wasm` with no JavaScript around
 * it; `wasm-bindgen` writes the glue that turns `Vec<f32>` into a
 * `Float32Array` and `Option<String>` into `string | undefined`.
 *
 * The outputs go to `src/wasm-simd/` and `src/wasm-scalar/`, which are generated
 * and gitignored — run this before `npm run typecheck`, `npm test` or
 * `npm run dev`. Each variant has its own cargo target directory so switching
 * flags does not rebuild the other variant's artifacts.
 */

import { execFileSync } from 'node:child_process';
import { mkdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const web = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const root = path.resolve(web, '..');
const manifest = path.join(root, 'Cargo.toml');
const { target_directory: targetDir } = JSON.parse(
  execFileSync(
    'cargo',
    ['metadata', '--manifest-path', manifest, '--format-version', '1', '--no-deps'],
    { encoding: 'utf8' },
  ),
);

const VARIANTS = [
  {
    name: 'simd',
    outName: 'umbra_wasm_simd',
    outDir: path.join(web, 'src', 'wasm-simd'),
    targetDirectory: path.join(targetDir, 'wasm-simd'),
    rustflags: '-C target-feature=+simd128',
  },
  {
    name: 'scalar',
    outName: 'umbra_wasm_scalar',
    outDir: path.join(web, 'src', 'wasm-scalar'),
    targetDirectory: path.join(targetDir, 'wasm-scalar'),
    rustflags: '-C target-feature=-simd128',
  },
];

for (const variant of VARIANTS) {
  execFileSync(
    'cargo',
    [
      'build',
      '--manifest-path',
      manifest,
      '-p',
      'umbra-wasm',
      '--target',
      'wasm32-unknown-unknown',
      '--release',
      '--target-dir',
      variant.targetDirectory,
    ],
    { stdio: 'inherit', env: { ...process.env, RUSTFLAGS: variant.rustflags } },
  );

  const artifact = path.join(
    variant.targetDirectory,
    'wasm32-unknown-unknown',
    'release',
    'umbra_wasm.wasm',
  );
  mkdirSync(variant.outDir, { recursive: true });
  try {
    execFileSync(
      'wasm-bindgen',
      [
        '--target',
        'web',
        '--out-dir',
        variant.outDir,
        '--out-name',
        variant.outName,
        artifact,
      ],
      { stdio: 'inherit' },
    );
  } catch (error) {
    console.error(
      '\nwasm-bindgen failed. It must match the `wasm-bindgen` version in Cargo.lock:\n' +
        '  cargo install wasm-bindgen-cli --version 0.2.130 --locked\n',
    );
    throw error;
  }

  const wasm = path.join(variant.outDir, `${variant.outName}_bg.wasm`);
  console.log(
    `${variant.outName}_bg.wasm: ${(statSync(wasm).size / 1024).toFixed(0)} KiB (before gzip, ${variant.rustflags})`,
  );
}
