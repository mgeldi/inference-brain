import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { pct } from '../../lib/format';
import { railWidths, type RailKind } from './memory';

const SEGMENT_CLASS: Readonly<Record<RailKind, string>> = {
  weights: 'bg-mem-weights',
  cache: 'bg-mem-cache',
  engine: 'bg-mem-engine',
  other: 'bg-mem-other',
  offload: 'bg-mem-offload',
  over: 'bg-mem-over',
};

export interface RailSegment {
  readonly kind: RailKind;
  readonly amount: number;
  /** The legend label ("Model weights"). */
  readonly label: string;
  /** The legend value, formatted for the locale ("21.4"). */
  readonly valueText: string;
}

interface MemoryRailProps {
  /** The pool's name ("GPU memory"); a node when the name carries a hint. */
  readonly pool: ReactNode;
  /** The used value, formatted ("27.4"). Not shown when a `headline` stands in its place. */
  readonly used?: string;
  /** The capacity with its unit ("/ 32 GB"). Not shown when a `headline` stands in its place. */
  readonly capacityText?: string;
  /** What stands at the right of the header instead of the used value and the capacity ("1.9 GB too little"). */
  readonly headline?: ReactNode;
  /** The pool's capacity in the unit of the segments. */
  readonly capacity: number;
  readonly segments: readonly RailSegment[];
  /**
   * Where the pool's own capacity lies, in percent of the rail: a 1 px mark for a bar drawn on a
   * scale wider than the pool (the memory card's three bars share one scale).
   */
  readonly markPct?: number;
  /** Reads the numbers for assistive technology; the legend repeats them as text. */
  readonly summary: string;
  /** Show the legend; the rail alone is for a pool that needs no breakdown. */
  readonly legend?: boolean;
  /** Two legend columns (the side panel). */
  readonly columns?: 1 | 2;
  readonly className?: string;
}

/**
 * One rail per memory pool: 8 px, radius 4, segments in component order with 2 px gaps and widths
 * proportional to capacity, a header that names the pool and the numbers, a legend that repeats them.
 */
export function MemoryRail({
  pool,
  used,
  capacityText,
  headline,
  capacity,
  segments,
  summary,
  legend = true,
  markPct,
  columns = 1,
  className,
}: MemoryRailProps): ReactNode {
  const widths = railWidths(segments, capacity);
  return (
    <div className={className}>
      <div className="mb-2 flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
        <span className="text-fg-2">{pool}</span>
        <span className="ml-auto whitespace-nowrap text-fg-3">
          {headline ?? (
            <>
              <b className="font-medium text-fg tabular-nums">{used}</b> {capacityText}
            </>
          )}
        </span>
      </div>
      <div role="img" aria-label={summary} className="relative flex h-2 gap-0.5 overflow-hidden rounded-[4px] bg-mem-free">
        {segments.map((segment, index) => (
          <i
            key={segment.kind}
            className={cn('block h-full flex-none', SEGMENT_CLASS[segment.kind])}
            style={{ width: pct(widths[index]?.widthPct ?? 0) }}
          />
        ))}
        {markPct === undefined ? null : (
          <span aria-hidden="true" className="absolute top-0 bottom-0 w-px bg-mem-mark" style={{ left: pct(markPct) }} />
        )}
      </div>
      {legend ? (
        <ul className={cn('mt-2.5 grid list-none gap-1 p-0 text-xs text-fg-2', columns === 2 && 'grid-cols-2 gap-x-5')}>
          {segments.map((segment) => (
            <li key={segment.kind} className="flex min-w-0 items-baseline gap-2">
              <span aria-hidden="true" className={cn('size-2 flex-none self-center rounded-[2px]', SEGMENT_CLASS[segment.kind])} />
              {/* A label wraps rather than ends in "…": "Andere Apps" read "Andere Ap…" in two columns (WIN-109). */}
              <span className="min-w-0 [overflow-wrap:anywhere]">{segment.label}</span>
              <span className="ml-auto text-fg tabular-nums">{segment.valueText}</span>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
