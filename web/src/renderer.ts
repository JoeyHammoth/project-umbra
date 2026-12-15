/**
 * The renderer ladder: WebGPU → WebGL2 → 2D canvas → static lines.
 *
 * Spec §1.5 and §5.10 ask for graceful degradation and make WebGPU optional: no
 * feature may depend on it. The choice is a pure function of the capabilities
 * the browser reports, so the fallback order is testable without a GPU, and a
 * notice comes with every step below the first so a reader knows the picture is
 * a fallback rather than the primary path.
 */

export type RendererKind = 'webgpu' | 'webgl2' | 'canvas2d' | 'static';

export interface RendererSupport {
  /** A WebGPU adapter was obtained. */
  webgpu: boolean;
  /** A WebGL2 context was created. */
  webgl2: boolean;
  /** A 2D canvas context was created. */
  canvas2d: boolean;
}

/** The first renderer this browser can run, in degradation order. */
export function chooseRenderer(support: RendererSupport): RendererKind {
  if (support.webgpu) return 'webgpu';
  if (support.webgl2) return 'webgl2';
  if (support.canvas2d) return 'canvas2d';
  return 'static';
}

/**
 * The visible notice for a fallback renderer, or null on the primary path.
 *
 * The wording names the rung that is active and why, so "drawn with the WebGL2
 * fallback" is a statement about this browser rather than a decoration.
 */
export function fallbackNotice(kind: RendererKind): string | null {
  switch (kind) {
    case 'webgpu':
      return null;
    case 'webgl2':
      return 'WebGPU is unavailable here: drawing the muon rain with the WebGL2 fallback.';
    case 'canvas2d':
      return 'No WebGPU or WebGL2 context here: the 2D pixels fallback is drawing the muon rain.';
    case 'static':
      return 'No canvas context here: showing the muon rain as static lines.';
  }
}
