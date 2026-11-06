import { cn } from '../../lib/cn';
import {
  DEFAULT_DOWNLOAD_PROGRESS,
  GLYPH_SHAPES,
  GLYPH_TONE,
  downloadArc,
  turns,
  type GlyphName,
  type GlyphTone,
  type Shape,
} from './glyphs';

export type GlyphSize = 12 | 16 | 20 | 24;
/** `current` takes the colour of the surrounding text (a glyph inside a button). */
export type GlyphColor = GlyphTone | 'current';

const TONE_CLASS: Readonly<Record<GlyphColor, string>> = {
  muted: 'text-fg-3',
  quiet: 'text-fg-2',
  good: 'text-good',
  bad: 'text-bad',
  current: '',
};

interface StateGlyphProps {
  readonly name: GlyphName;
  readonly size?: GlyphSize;
  /** Overrides the colour the state calls for. */
  readonly color?: GlyphColor;
  /** Percent of a `dl` glyph; ignored by the others. */
  readonly progress?: number;
  /** Stops the turn of a loading glyph (reduced motion does so by itself). */
  readonly still?: boolean;
  readonly className?: string;
}

function drawShape(shape: Shape, index: number, name: GlyphName, progress: number) {
  if (shape.kind === 'dot') return <circle key={index} cx="8" cy="8" r={shape.r} className="fill-current" />;
  if (shape.kind === 'circle') {
    const common = { cx: 8, cy: 8, r: shape.r } as const;
    if (shape.paint === 'fill') return <circle key={index} {...common} className="fill-current" />;
    return (
      <circle
        key={index}
        {...common}
        fill="none"
        strokeWidth="1.5"
        strokeDasharray={shape.dash}
        strokeOpacity={shape.paint === 'faint' ? 0.3 : undefined}
        className="stroke-current"
      />
    );
  }
  const d = name === 'dl' && shape.paint === 'stroke' ? downloadArc(progress) : shape.d;
  if (shape.paint === 'fill') return <path key={index} d={d} className="fill-current" />;
  if (shape.paint === 'cutout') {
    return (
      <path
        key={index}
        d={d}
        fill="none"
        strokeWidth="1.6"
        strokeLinecap="round"
        strokeLinejoin="round"
        className="stroke-panel"
      />
    );
  }
  return (
    <path
      key={index}
      d={d}
      fill="none"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      className="stroke-current"
    />
  );
}

/**
 * A model-state glyph: a silhouette on a 16 px grid. It is decoration (`aria-hidden`); the label
 * beside it carries the state. Loading and restoring turn once per `--ib-duration-spin`.
 */
export function StateGlyph({ name, size = 16, color, progress = DEFAULT_DOWNLOAD_PROGRESS, still = false, className }: StateGlyphProps) {
  return (
    <svg
      viewBox="0 0 16 16"
      width={size}
      height={size}
      aria-hidden="true"
      focusable="false"
      data-glyph={name}
      className={cn('flex-none', TONE_CLASS[color ?? GLYPH_TONE[name]], turns(name) && !still && 'animate-spin', className)}
    >
      {GLYPH_SHAPES[name].map((shape, index) => drawShape(shape, index, name, progress))}
    </svg>
  );
}
