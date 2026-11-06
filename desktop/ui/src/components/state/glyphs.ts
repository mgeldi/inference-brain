// The custom state glyphs of DESIGN.md "Model States": drawn on a 16 px grid at 1.5 px, not Lucide.
// The data lives here, apart from the React component, so that a test can compare the silhouettes
// (no two states may share one) and so that the arc of a download can be computed.

/** The seven lifecycle states. */
export const MODEL_STATES = ['none', 'loading', 'restoring', 'ready', 'sleeping', 'lent', 'failed'] as const;
/** Glyphs that are not lifecycle states: inventory, placement and download progress. */
export const SUPPORTING_GLYPHS = ['stopped', 'half', 'dl'] as const;
export const GLYPH_NAMES = [...MODEL_STATES, ...SUPPORTING_GLYPHS] as const;

export type ModelState = (typeof MODEL_STATES)[number];
export type GlyphName = (typeof GLYPH_NAMES)[number];

/** How a shape is painted: a line, a fill, a faint ring, or the mark cut out of a disc. */
export type Paint = 'stroke' | 'faint' | 'fill' | 'cutout';

export type Shape =
  | { readonly kind: 'circle'; readonly r: number; readonly paint: Paint; readonly dash?: string }
  | { readonly kind: 'dot'; readonly r: number }
  | { readonly kind: 'path'; readonly d: string; readonly paint: Paint };

const RING: Shape = { kind: 'circle', r: 6, paint: 'stroke' };
const FAINT_RING: Shape = { kind: 'circle', r: 6, paint: 'faint' };

/** The arc of a determinate download: from twelve o'clock clockwise, `progress` percent of the ring. */
export function downloadArc(progress: number): string {
  const clamped = Math.min(100, Math.max(0, progress));
  if (clamped <= 0) return '';
  const angle = Math.min(clamped, 99.99) * 3.6 * (Math.PI / 180);
  const x = 8 + 6 * Math.sin(angle);
  const y = 8 - 6 * Math.cos(angle);
  const large = angle > Math.PI ? 1 : 0;
  return `M8 2A6 6 0 ${String(large)} 1 ${x.toFixed(2)} ${y.toFixed(2)}`;
}

/** The progress the `dl` glyph shows when the caller gives none (the specimen's 38 %). */
export const DEFAULT_DOWNLOAD_PROGRESS = 38;

/** Every glyph as a list of shapes, painted in this order on the 16 x 16 grid. */
export const GLYPH_SHAPES: Readonly<Record<GlyphName, readonly Shape[]>> = {
  none: [{ kind: 'circle', r: 6, paint: 'stroke', dash: '2.2 2.2' }],
  loading: [FAINT_RING, { kind: 'path', d: 'M8 2a6 6 0 0 1 6 6', paint: 'stroke' }],
  restoring: [FAINT_RING, { kind: 'path', d: 'M8 2a6 6 0 1 1-6 6', paint: 'stroke' }, { kind: 'dot', r: 1.75 }],
  ready: [
    { kind: 'circle', r: 7, paint: 'fill' },
    { kind: 'path', d: 'm5 8.25 2 2 4-4.5', paint: 'cutout' },
  ],
  sleeping: [{ kind: 'path', d: 'M12.9 10.1A5.6 5.6 0 0 1 5.9 3.1a5.6 5.6 0 1 0 7 7z', paint: 'fill' }],
  lent: [RING, { kind: 'path', d: 'M6 10l4-4M6.75 6H10v3.25', paint: 'stroke' }],
  failed: [
    { kind: 'circle', r: 7, paint: 'fill' },
    { kind: 'path', d: 'm5.75 5.75 4.5 4.5m0-4.5-4.5 4.5', paint: 'cutout' },
  ],
  stopped: [RING],
  half: [RING, { kind: 'path', d: 'M8 2a6 6 0 0 0 0 12z', paint: 'fill' }],
  dl: [FAINT_RING, { kind: 'path', d: downloadArc(DEFAULT_DOWNLOAD_PROGRESS), paint: 'stroke' }],
};

/** The colour of a glyph: only `ready` and `failed` carry one (DESIGN.md "Model States"). */
export type GlyphTone = 'muted' | 'quiet' | 'good' | 'bad';

export const GLYPH_TONE: Readonly<Record<GlyphName, GlyphTone>> = {
  none: 'muted',
  stopped: 'muted',
  loading: 'quiet',
  restoring: 'quiet',
  sleeping: 'quiet',
  lent: 'quiet',
  half: 'quiet',
  dl: 'quiet',
  ready: 'good',
  failed: 'bad',
};

/** The two glyphs that turn while a state lasts. */
export function turns(name: GlyphName): boolean {
  return name === 'loading' || name === 'restoring';
}

/** One string per glyph that changes whenever its drawing changes; the silhouette test compares these. */
export function silhouette(name: GlyphName): string {
  return JSON.stringify(GLYPH_SHAPES[name]);
}
