// The answer-speed chart as both pages draw it: the start page looks at it, Activity also zooms it.
import { useMemo, type ReactNode } from 'react';

import { TimeChart, type TimeChartSeries, type Zooming } from '../../components/charts/TimeChart';
import { useI18n } from '../../i18n/react';
import { Legend } from '../activity/parts';
import type { LeaseGap } from '../activity/series';
import { stamp, whenOf } from '../activity/time';
import type { SpeedLine } from './speedLine';

interface SpeedChartProps {
  readonly line: SpeedLine;
  /** What a dot is: one request, or a 5-second sample of an engine that reports none. */
  readonly dotsLabel: string;
  /** The trend window in ms, named in the legend. */
  readonly trendMs: number;
  /** The length of the window and its name ("5 min"). */
  readonly spanMs: number;
  readonly rangeText: string;
  /** The speed of the answer that is written now. */
  readonly running: number | null;
  readonly summary: string;
  readonly empty: string;
  readonly nowMs: number;
  readonly zooming?: Zooming;
  readonly gaps?: readonly LeaseGap[];
  readonly notes?: readonly string[];
}

const DAY_MS = 24 * 60 * 60_000;
const NONE: readonly never[] = [];

/** The chart with its legend. */
export function SpeedChart({ line, dotsLabel, trendMs, spanMs, rangeText, running, summary, empty, nowMs, zooming, gaps = NONE, notes = NONE }: SpeedChartProps): ReactNode {
  const i18n = useI18n();
  const { t, format } = i18n;
  const zoom = zooming?.zoom ?? null;
  const days = spanMs >= DAY_MS;
  const trendLabel = t('activity.chart.trend', { window: format.duration(trendMs) });
  const series = useMemo<TimeChartSeries[]>(
    () => [
      { id: 'decode', label: dotsLabel, values: line.dots, kind: 'points', color: 'iris' },
      { id: 'trend', label: trendLabel, values: line.trend, kind: 'line', color: 'iris' },
    ],
    [dotsLabel, line, trendLabel],
  );
  return (
    <TimeChart
      className="mt-4 min-h-0"
      times={line.times}
      series={series}
      live={{ spanMs, head: running }}
      {...(zooming === undefined ? {} : { zooming })}
      syncKey="activity"
      formatValue={(value) => format.number(value, Number.isInteger(value) ? 0 : 1)}
      formatTick={(value, decimals) => format.number(value, decimals)}
      formatTime={(ms) => stamp(i18n, ms, nowMs, days)}
      unit={t('activity.speed.promptUnit')}
      noData={t('activity.chart.noData')}
      summary={summary}
      empty={empty}
      emptyAxisMax={150}
      // Zoomed, the ends name the span's own times; the range's words would say the wrong time.
      startLabel={zoom === null ? t('activity.chart.ago', { time: rangeText }) : whenOf(i18n, zoom.fromMs, nowMs)}
      endLabel={zoom === null ? t('activity.chart.now') : whenOf(i18n, zoom.toMs, nowMs)}
      table={{
        showTable: t('activity.chart.showTable'),
        showChart: t('activity.chart.showChart'),
        timeHeader: t('activity.chart.timeHeader'),
        rowLabel: (index) => stamp(i18n, line.times[index] ?? nowMs, nowMs, days),
      }}
      legend={<Legend series={trendLabel} swatch="bg-iris" samples={dotsLabel} gaps={gaps} nowMs={nowMs} notes={notes} />}
      testId="speed"
    />
  );
}
