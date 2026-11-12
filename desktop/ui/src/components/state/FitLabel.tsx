import { TriangleAlert } from 'lucide-react';

import { cn } from '../../lib/cn';
import { Icon } from '../ui/Icon';
import { StateGlyph } from './StateGlyph';

export type FitTone = 'good' | 'half' | 'tight' | 'no' | 'missing' | 'idle';

const TEXT: Readonly<Record<FitTone, string>> = {
  good: 'text-fg-2',
  half: 'text-fg-2',
  tight: 'text-fg-2',
  no: 'text-bad-fg',
  missing: 'text-warn-fg',
  idle: 'text-fg-3',
};

interface FitLabelProps {
  readonly tone: FitTone;
  /** The verdict in words: "Fits GPU", "Uses RAM, slower", "Tight, most RAM", "Too big for vLLM". */
  readonly label: string;
  /** The verdict's full words where the label is their short form: the tooltip, and read to a screen reader. */
  readonly detail?: string | undefined;
  readonly className?: string;
}

/** The fit verdict beside a fit bar: always a glyph and words, colour only where it is blocking. */
export function FitLabel({ tone, label, detail, className }: FitLabelProps) {
  return (
    <span className={cn('inline-flex max-w-full items-center gap-1.5', TEXT[tone], className)}>
      {tone === 'good' ? <StateGlyph name="ready" /> : null}
      {tone === 'half' ? <StateGlyph name="half" /> : null}
      {tone === 'tight' || tone === 'missing' ? <Icon icon={TriangleAlert} className="text-warn" /> : null}
      {tone === 'no' ? <StateGlyph name="failed" /> : null}
      {tone === 'idle' ? <StateGlyph name="none" /> : null}
      <span className="min-w-0 line-clamp-2" title={detail ?? label}>
        {label}
      </span>
      {detail === undefined ? null : <span className="sr-only">{detail}</span>}
    </span>
  );
}
