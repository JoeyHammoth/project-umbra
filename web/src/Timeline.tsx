/**
 * A8's sequential test, drawn: the running log-likelihood ratio against the Wald
 * band it is tested against.
 *
 * The figure is the boundary's own output rather than a re-derivation: the trace
 * arrives as one `Float32Array` the worker transferred, and `A`/`B` arrive with
 * it, so a plot cannot be drawn against a band the test was not using. That is
 * the same reason `SrtPoint` carries both ends of the band on every point.
 */

export interface TimelineProps {
  /** Cumulative log-likelihood ratio, one entry per window consumed. */
  llr: Float32Array;
  /** `A`, the upper boundary in nats. */
  upper: number;
  /** `B`, the lower boundary. */
  lower: number;
  /** Crossing window, or `null` when the stream ran out of windows inside. */
  stoppedAt: number | null;
  crossing: 'upper' | 'lower' | 'none';
  /** Seconds of exposure per window. */
  windowS: number;
  /** Windows consumed. */
  windows: number;
  /** Template centre the alternative sits at. */
  voxel: number;
  /** Amplitude the scan fitted there. */
  alpha: number;
}

const WIDTH = 560;
const HEIGHT = 140;
const PAD = 14;

/** The crossing in words, with the decision it does and does not support. */
function describeCrossing(props: TimelineProps): string {
  const boundary =
    props.crossing === 'upper'
      ? `the upper boundary A = ${props.upper.toFixed(1)}, so the peak's own alternative is favoured`
      : props.crossing === 'lower'
        ? `the lower boundary B = ${props.lower.toFixed(1)}, so the data favour no void over the peak's alternative`
        : 'no boundary';
  if (props.stoppedAt === null) {
    return `The ratio never left the band in ${props.windows} windows, so this exposure decides nothing; the forecast is what says how much longer it would need.`;
  }
  return `The trace reached ${boundary} after ${props.windows} of the windows it was given — at ${(
    props.windowS * props.windows
  ).toFixed(0)} s of the exposure.`;
}

export function Timeline(props: TimelineProps) {
  const values = Array.from(props.llr);
  if (values.length === 0) return null;
  // The frame is the band, not the data: a trace that never approaches a
  // boundary must not be drawn filling the panel, or a quiet stream would look
  // like a decision waiting to happen.
  let low = Math.min(props.lower, ...values);
  let high = Math.max(props.upper, ...values);
  const span = high - low || 1;
  low -= span * 0.04;
  high += span * 0.04;
  const at = (index: number) =>
    PAD + (index / Math.max(1, values.length - 1)) * (WIDTH - 2 * PAD);
  const level = (value: number) =>
    HEIGHT - PAD - ((value - low) / (high - low)) * (HEIGHT - 2 * PAD);
  const trace = values
    .map((value, index) => `${index === 0 ? 'M' : 'L'}${at(index).toFixed(1)} ${level(value).toFixed(1)}`)
    .join(' ');
  const final = values[values.length - 1] ?? 0;
  const stopped = props.stoppedAt === null ? null : at(props.stoppedAt);

  return (
    <figure className="timeline">
      <svg
        data-testid="timeline"
        role="img"
        aria-label={`A8 sequential log-likelihood ratio over ${props.windows} exposure windows, upper boundary ${props.upper.toFixed(
          2,
        )} and lower ${props.lower.toFixed(2)}, crossing ${props.crossing}.`}
        data-windows={props.windows}
        data-stopped-at={props.stoppedAt ?? ''}
        data-crossing={props.crossing}
        data-upper={props.upper}
        data-lower={props.lower}
        data-final={final}
        data-voxel={props.voxel}
        data-alpha={props.alpha}
        viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
        width="100%"
      >
        <line
          className="srt-upper"
          x1={PAD}
          x2={WIDTH - PAD}
          y1={level(props.upper)}
          y2={level(props.upper)}
        />
        <line
          className="srt-lower"
          x1={PAD}
          x2={WIDTH - PAD}
          y1={level(props.lower)}
          y2={level(props.lower)}
        />
        <line
          className="srt-zero"
          x1={PAD}
          x2={WIDTH - PAD}
          y1={level(0)}
          y2={level(0)}
        />
        <path className="srt-trace" d={trace} />
        {stopped === null ? null : (
          <circle className="srt-stop" cx={stopped} cy={level(final)} r={3.5} />
        )}
        <text x={PAD + 4} y={level(props.upper) - 5}>
          A = {props.upper.toFixed(1)}
        </text>
        <text x={PAD + 4} y={level(props.lower) + 13}>
          B = {props.lower.toFixed(1)}
        </text>
      </svg>
      <figcaption>
        <strong>A8 sequential test.</strong> The alternative is the scan&rsquo;s own
        peak — voxel {props.voxel}, amplitude {props.alpha.toFixed(2)} — so this is
        how long that claim takes to be decided, not how long any void would.
        Windows are {props.windowS.toFixed(0)} s of the recorded exposure, and the
        trace is a multinomial split of the stored counts, conditional on them.{' '}
        {describeCrossing(props)}
      </figcaption>
    </figure>
  );
}
