/**
 * Which wasm module this browser can run.
 *
 * The two builds differ only in `target-feature=+simd128` / `-simd128`. Probing
 * with a tiny module that actually uses a `v128` instruction is a stronger
 * answer than parsing the user agent: `WebAssembly.validate` on the probe is
 * the same engine check the module will face when it is instantiated, and a
 * browser that refuses the probe gets the scalar build.
 *
 * Plain TypeScript with no DOM dependency, so `node --test` covers both answers
 * by injecting the validator.
 */

/**
 * A minimal wasm module whose body is `i32.const 0; i8x16.splat; i8x16.all_true`
 * — one SIMD opcode, so validate succeeds only when `simd128` is supported.
 */
export const SIMD_PROBE = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0,
  1, 5, 1, 96, 0, 1, 123,
  3, 2, 1, 0,
  10, 10, 1, 8, 0, 65, 0, 253, 15, 253, 98, 11,
]);

/** Whether this engine supports the SIMD build. */
export function supportsSimd(
  validate: (bytes: BufferSource) => boolean = (bytes) => WebAssembly.validate(bytes),
): boolean {
  try {
    return Boolean(validate(SIMD_PROBE));
  } catch {
    return false;
  }
}
