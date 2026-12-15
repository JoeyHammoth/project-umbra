/**
 * The hero's instrument figure.
 *
 * It is the default scene's geometry drawn as a schematic: a pyramid over a
 * corridor, one detector in its trench, and the muon flux falling through all of
 * it. The picture carries the page's own claim — rock attenuates the flux, a void
 * does not, and the detector is what turns that difference into counts — without
 * printing a number that a stage has not measured.
 *
 * Decorative by construction: `aria-hidden`, no text baked into the drawing, and
 * every mark is a token colour, so both themes and the project's hue drive it.
 * The motion is CSS only and stops under `prefers-reduced-motion`; the static
 * frame is the same drawing with the streaks held still.
 */

type Muon = {
  /** `M x1 y1 L x2 y2`, in the 480 x 340 viewBox. */
  d: string;
  /** Seconds before this streak enters, so the shower is not synchronised. */
  delay: number;
  /** True when the track passes through the void and reaches the detector. */
  through?: boolean;
  /** A short draw: stroke width, for the heaviest tracks. */
  thin?: boolean;
};

const MUONS: Muon[] = [
  { d: 'M20 -10 L132 300', delay: 0 },
  { d: 'M64 -24 L196 300', delay: 1.6, thin: true },
  { d: 'M112 -18 L236 296', delay: 0.7, through: true },
  { d: 'M170 -30 L262 300', delay: 2.4 },
  { d: 'M214 -12 L292 300', delay: 1.1 },
  { d: 'M268 -26 L318 288', delay: 3.1, thin: true },
  { d: 'M318 -14 L392 300', delay: 0.3 },
  { d: 'M372 -28 L446 316', delay: 2.0, thin: true },
  { d: 'M146 -8 L214 214', delay: 1.3, thin: true },
  { d: 'M300 -34 L252 246', delay: 2.7, through: true },
];

export function MuonFigure({ className }: { className?: string }) {
  return (
    <svg
      className={className}
      viewBox="0 0 480 340"
      role="presentation"
      aria-hidden="true"
      focusable="false"
    >
      {/* The fan of directions this detector can see through the pyramid. */}
      <polygon className="fig-fan" points="240,310 96,300 384,300" />

      {/* Ground and the detector's trench. */}
      <line className="fig-ground" x1="24" y1="300" x2="456" y2="300" />
      <rect className="fig-detector" x="212" y="306" width="56" height="16" rx="3" />

      {/* The rock: the pyramid's cross-section. */}
      <polygon className="fig-rock" points="240,64 424,300 56,300" />
      <polygon className="fig-rock-line" points="240,64 424,300 56,300" />

      {/* What is hidden: a chamber with a corridor up to the surface. */}
      <rect className="fig-void" x="150" y="252" width="180" height="26" rx="13" />
      <rect className="fig-void" x="226" y="152" width="28" height="100" />

      {/* The flux. Rock absorbs most of it; the tracks through the void reach
          the trench darker and brighter than the rest. */}
      {MUONS.map((muon, index) => (
        <path
          key={index}
          className={`fig-muon${muon.through ? ' is-through' : ''}${
            muon.thin ? ' is-thin' : ''
          }`}
          d={muon.d}
          pathLength={100}
          style={{ animationDelay: `${muon.delay}s` }}
        />
      ))}

      {/* Four corner ticks: the frame an instrument display is read inside. */}
      <g className="fig-ticks">
        <path d="M24 36v-12h12" />
        <path d="M456 36v-12h-12" />
        <path d="M24 328v12h12" />
        <path d="M456 328v12h-12" />
      </g>
    </svg>
  );
}
