// The head of the page: the title, one line of what it covers, the time range of the two charts and
// the window the charts are zoomed to. The range control offers only what the data can fill: 5 min
// always, 1 h once an hour of samples exists, 24 h only when the daemon keeps a persisted history.
// While the charts are zoomed, the head names the span ("14:05–14:20") and offers the way back.
import type { ReactNode } from 'react';

import { Button } from '../../components/ui/Button';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { useI18n } from '../../i18n/react';
import type { ZoomWindow } from '../../components/charts/zoom';
import type { RangeId } from './series';
import { RANGE_LABEL } from './SpeedCard';
import { spanOf } from './time';

interface ActivityHeadProps {
  readonly range: RangeId;
  readonly ranges: readonly RangeId[];
  readonly onRange: (range: RangeId) => void;
  /** The zoomed window, if the reader dragged one open. */
  readonly zoom: ZoomWindow | null;
  readonly onZoomReset: () => void;
  readonly nowMs: number;
  /** Under the line: the words of an action that did not go through. */
  readonly children?: ReactNode;
}

/** The head. */
export function ActivityHead({ range, ranges, onRange, zoom, onZoomReset, nowMs, children }: ActivityHeadProps) {
  const i18n = useI18n();
  const { t, dynamic } = i18n;
  const span = zoom === null ? '' : spanOf(i18n, zoom.fromMs, zoom.toMs, nowMs);
  return (
    <div className="mb-6">
      <div className="flex items-start gap-4 max-[699px]:flex-wrap">
        <div className="min-w-0">
          <h1 className="m-0 text-xl font-semibold">{t('activity.title')}</h1>
          <p className="m-0 mt-1 text-fg-2">{t('activity.sub', { range: dynamic(RANGE_LABEL[range]) })}</p>
        </div>
        <div className="ml-auto flex flex-none flex-wrap items-center justify-end gap-3 max-[699px]:ml-0">
          {zoom === null ? null : (
            <div className="flex items-center gap-2">
              <span aria-label={t('activity.zoom.span', { span })} data-zoom-span className="text-sm tabular-nums text-fg-2">
                {span}
              </span>
              <Button variant="secondary" size="sm" onClick={onZoomReset}>
                {t('activity.zoom.reset')}
              </Button>
            </div>
          )}
          {ranges.length > 1 ? (
            <SegmentedControl
              label={t('activity.range.label')}
              value={range}
              onValueChange={onRange}
              options={ranges.map((id) => ({ value: id, label: dynamic(RANGE_LABEL[id]) }))}
            />
          ) : null}
        </div>
      </div>
      {children}
    </div>
  );
}
