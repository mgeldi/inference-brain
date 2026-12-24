// The small parts the Activity cards share: a figure (a label and its number), the legend under a
// chart (the line's key and the notes for the gaps a lease left) and the failure line.
import { X } from 'lucide-react';

import { StateGlyph } from '../../components/state/StateGlyph';
import { IconButton } from '../../components/ui/Button';
import { RollingNumber } from '../../components/ui/RollingNumber';
import { cn } from '../../lib/cn';
import { useI18n } from '../../i18n/react';
import type { ReactNode } from 'react';
import type { RunningNow } from '../speed/speedLine';
import type { LeaseGap } from './series';
import { spanOf, whenOf } from './time';

/** `Peak 134.0`: a label and its number, the number a step stronger. */
export function Figure({ label, value }: { readonly label: string; readonly value?: string }) {
  return (
    <span className="inline-flex gap-1">
      {label}
      {value === undefined ? null : <b className="font-medium text-fg-2 tabular-nums">{value}</b>}
    </span>
  );
}

/** `Now 128.4`, with a pulse: the speed of the answer that is written at this moment; before its first
 * token, that the prompt is being read, which takes long for a long one. */
export function Running({ now }: { readonly now: RunningNow | null }) {
  const { t, format } = useI18n();
  if (now === null) return null;
  const { speed } = now;
  if (speed === null) {
    return (
      <span className="inline-flex items-baseline gap-1" data-running-reading>
        <i aria-hidden="true" className="ib-running-dot self-center" />
        {t('activity.chart.reading')}
      </span>
    );
  }
  return (
    <span className="inline-flex items-baseline gap-1" data-running-speed>
      <i aria-hidden="true" className="ib-running-dot self-center" />
      {t('activity.chart.now')}
      <b className="font-medium text-fg-2 tabular-nums">
        <RollingNumber value={speed} format={(value) => format.number(value, 1)} />
      </b>
    </span>
  );
}

/** The row of figures under a card's hero number. */
export function Figures({ children }: { readonly children: ReactNode }) {
  return <p className="m-0 mt-1 flex min-h-5 flex-wrap gap-x-4 text-fg-3">{children}</p>;
}

interface LegendProps {
  /** What the line is, with the colour it is drawn in. */
  readonly series: string;
  readonly swatch: 'bg-iris' | 'bg-series-3';
  /** The sample dots under the trend, named ("Samples" / "Einzelwerte"), when the chart draws them. */
  readonly samples?: string;
  readonly gaps: readonly LeaseGap[];
  readonly nowMs: number;
  /** Quiet notes after the key ("All programs count. Memory, disks, fans and the power supply are not measured."). */
  readonly notes?: readonly string[];
}

/** Under a chart: the key of the line, a note for every gap a lease left, and an optional quiet line. */
export function Legend({ series, swatch, samples, gaps, nowMs, notes = [] }: LegendProps) {
  const { t } = useI18n();
  const i18n = useI18n();
  return (
    <div className="mt-2.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-fg-3">
      <span className="inline-flex items-center gap-1.5">
        <i aria-hidden="true" className={cn('inline-block h-0.5 w-3.5 rounded-full', swatch)} />
        {series}
      </span>
      {samples === undefined ? null : (
        <span className="inline-flex items-center gap-1.5">
          <i aria-hidden="true" className="inline-block size-1.5 rounded-full bg-fg-3" />
          {samples}
        </span>
      )}
      {gaps.map((gap) => (
        <span key={`${gap.holder}-${String(gap.fromMs)}`} data-gap>
          {t(gap.ongoing ? 'activity.gap.ongoing' : 'activity.gap.ended', {
            span: gap.ongoing ? whenOf(i18n, gap.fromMs, nowMs) : spanOf(i18n, gap.fromMs, gap.toMs, nowMs),
            holder: gap.holder,
          })}
        </span>
      ))}
      {notes.map((note) => (
        <span key={note}>{note}</span>
      ))}
    </div>
  );
}

/** The words of an action that did not go through, under the head, with its way out. */
export function Failure({ words, onDismiss }: { readonly words: string; readonly onDismiss: () => void }) {
  const { t } = useI18n();
  return (
    <p role="alert" className="m-0 mb-4 flex items-start gap-2 text-bad-fg">
      <StateGlyph name="failed" className="mt-0.5" />
      <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">{words}</span>
      <IconButton icon={X} label={t('activity.dismiss')} dense onClick={onDismiss} />
    </p>
  );
}
