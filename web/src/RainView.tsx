/**
 * The muon rain, drawn.
 *
 * The panel is the same canvas the reconstruction uses — one pixel per voxel,
 * scaled by CSS — so a track lands on the voxel it crossed rather than on an
 * arbitrary 640 × 480 stage. What it adds is the thing no density map can show:
 * that the counts are individual muons arriving at angles, and that the thick
 * directions are visibly sparser than the thin ones.
 *
 * The caption states the sample size and that the picture is a projection: the
 * built operator is a 2-D slice, so a track's `z` is held at zero and the rain is
 * honest about being a slice rather than a volume.
 */

import { useEffect, useRef, useState } from 'react';

import { paintRain } from './rain.ts';
import type { RainGeometry } from './rain.ts';

export interface RainViewProps {
  /** Packed survivors, `stride` floats each; null before the task lands. */
  tracks: Float32Array | null;
  /** Values per track, as the core reported them. */
  stride: number;
  /** Muons drawn, before survival. */
  generated: number;
  /** Muons that reached their cell. */
  survivors: number;
  /** Round trip of the task, in milliseconds. */
  ms: number;
  /** Scene geometry, so world metres map to voxels. */
  geometry: RainGeometry;
}

export function RainView({
  tracks,
  stride,
  generated,
  survivors,
  ms,
  geometry,
}: RainViewProps) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [drawn, setDrawn] = useState(0);

  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const context = element.getContext('2d');
    if (!context) return;
    context.clearRect(0, 0, element.width, element.height);
    if (!tracks || tracks.length === 0) {
      setDrawn(0);
      return;
    }
    const painted = paintRain(tracks, stride, geometry);
    context.putImageData(
      new ImageData(painted.data, geometry.width, geometry.height),
      0,
      0,
    );
    setDrawn(painted.drawn);
  }, [tracks, stride, geometry.width, geometry.height, geometry.h, geometry.origin]);

  const fraction = generated > 0 ? survivors / generated : 0;
  return (
    <figure className="rain">
      <canvas
        ref={canvas}
        data-testid="rain"
        data-drawn={drawn}
        data-survivors={survivors}
        width={geometry.width}
        height={geometry.height}
        aria-label={`Muon rain: ${survivors} muons of ${generated} drawn reached a detector, ${drawn} of them drawn crossing the scene.`}
      />
      <figcaption>
        {generated === 0
          ? 'Waiting for the muon sample…'
          : `${generated.toLocaleString('en-US')} muons drawn from the flux, ${survivors.toLocaleString('en-US')} reached a detector (${(fraction * 100).toFixed(1)}%); ${drawn} of those cross the scene above. Brighter tracks carried more energy. The slice geometry holds the out-of-plane direction at zero, so this is the operator's own plane rather than a volume.`}{' '}
        {generated > 0 ? `The sample took ${Math.round(ms)} ms, round trip.` : ''}
      </figcaption>
    </figure>
  );
}
