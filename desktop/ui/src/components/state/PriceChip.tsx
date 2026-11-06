import type { ReactNode } from 'react';

import { cn } from '../../lib/cn';
import { Icon } from '../ui/Icon';
import { StateGlyph } from './StateGlyph';
import { TriangleAlert } from 'lucide-react';

export type ChipTone = 'neutral' | 'tight' | 'nofit' | 'unknown';

const TONE: Readonly<Record<ChipTone, string>> = {
  neutral: 'border-line-strong text-fg-2',
  tight: 'border-warn/45 bg-warn-soft text-warn-fg',
  nofit: 'border-bad/45 bg-bad-soft text-bad-fg',
  unknown: 'border-dashed border-line-strong text-fg-3',
};

interface PriceChipProps {
  /** The verdict's own thresholds: quiet, amber for a tight launch, red for one that does not fit. */
  readonly tone: ChipTone;
  /** The figure ("7.2 GB"), or the dash when the estimate cannot price this option. */
  readonly children: ReactNode;
  /** Why this is the figure, in the card's words; for a dash, why there is none. */
  readonly title: string;
  /** The swatch that says what kind of memory this is (copper for the cache, grey for system memory). */
  readonly swatch?: 'cache' | 'weights' | 'offload';
  readonly className?: string;
}

/**
 * The price of one option, beside the option itself: the same figure the memory card works out, for
 * the launch this option is. Colour is the third channel and follows the card's thresholds — amber
 * when the launch is tight, red when it does not fit — and the glyph and the words in `title` carry
 * the same verdict on their own.
 */
export function PriceChip({ tone, children, title, swatch, className }: PriceChipProps) {
  return (
    <span
      // The tone, on the element: the review protocol and the e2e read the price of an option by
      // this hook, in the colour's place.
      data-price={tone}
      className={cn(
        'inline-flex h-5 items-center gap-1 rounded-sm border px-1.5 text-2xs leading-4 font-medium whitespace-nowrap tabular-nums',
        TONE[tone],
        className,
      )}
      title={title}
    >
      {tone === 'nofit' ? <StateGlyph name="failed" size={12} /> : null}
      {tone === 'tight' ? <Icon icon={TriangleAlert} className="size-3" /> : null}
      {tone === 'neutral' && swatch !== undefined ? <i aria-hidden="true" className={SWATCH[swatch]} /> : null}
      {children}
    </span>
  );
}

/** The kind of memory a price names, in the rail's own colours. */
const SWATCH: Readonly<Record<'cache' | 'weights' | 'offload', string>> = {
  cache: 'size-[7px] rounded-full bg-mem-cache',
  weights: 'size-[7px] rounded-full bg-mem-weights',
  offload: 'size-[7px] rounded-full bg-mem-offload',
};
