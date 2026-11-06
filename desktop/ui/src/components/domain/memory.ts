// The arithmetic of the memory drawings, apart from the components so that a test can pin it.

/** The one fixed scale of every fit bar in a view: 0 to 128 GB on this hardware (DESIGN.md "Fit bar"). */
export const FIT_SCALE_GB = 128;
/** The GPU's size, where the 1 px capacity mark sits (a 32 GB card). */
export const GPU_MARK_GB = 32;

export interface FitBarGeometry {
  /** Widths and position as percent of the track. */
  readonly gpuPct: number;
  readonly ramPct: number;
  readonly markPct: number;
}

const clampPct = (value: number): number => Math.min(100, Math.max(0, value));

/**
 * Where the parts of a placement sit on the fixed scale. The RAM part starts where the GPU part
 * ends; together they never run past the track, and a negative or missing size draws nothing.
 */
export function fitBarGeometry(
  gpuGb: number,
  ramGb: number,
  scaleGb: number = FIT_SCALE_GB,
  markGb: number = GPU_MARK_GB,
): FitBarGeometry {
  const gpuPct = clampPct((Math.max(0, gpuGb) / scaleGb) * 100);
  const ramPct = Math.min(100 - gpuPct, clampPct((Math.max(0, ramGb) / scaleGb) * 100));
  return { gpuPct, ramPct, markPct: clampPct((markGb / scaleGb) * 100) };
}

/** The kinds of segment of a memory rail, in the order they are drawn: weights, cache, engine, other. */
export type RailKind = 'weights' | 'cache' | 'engine' | 'other' | 'offload' | 'over';

export interface RailSegmentInput {
  readonly kind: RailKind;
  /** The amount in the pool's unit (GB, tokens). */
  readonly amount: number;
}

export interface RailSegmentWidth {
  readonly kind: RailKind;
  /** Percent of the rail. */
  readonly widthPct: number;
}

/**
 * The widths of the segments of one pool: proportional to the pool's capacity. When the total is
 * more than the capacity (does not fit) the rail rescales to the total, so the over-capacity
 * segment is drawn instead of being cut off.
 */
export function railWidths(segments: readonly RailSegmentInput[], capacity: number): readonly RailSegmentWidth[] {
  const total = segments.reduce((sum, segment) => sum + Math.max(0, segment.amount), 0);
  const basis = Math.max(capacity, total);
  if (basis <= 0) return segments.map((segment) => ({ kind: segment.kind, widthPct: 0 }));
  return segments.map((segment) => ({ kind: segment.kind, widthPct: (Math.max(0, segment.amount) / basis) * 100 }));
}

/**
 * Where a pool's own capacity lies on a scale wider than the pool: the 1 px mark that says where
 * the card, the machine's memory or the model's file ends when several bars share one scale.
 * `null` when there is no scale to mark, and a pool wider than the scale stands at the end of it.
 */
export function railMarkPct(poolCapacity: number, scale: number): number | null {
  if (scale <= 0) return null;
  return clampPct((Math.max(0, poolCapacity) / scale) * 100);
}
