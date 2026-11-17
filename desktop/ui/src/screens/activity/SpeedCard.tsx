// The answer-speed card: the decode speed of the range as the hero, and what a reader needs to judge
// it — the context depth it was measured at, the real prefill speed of the new part of the prompts,
// the middle of those new parts, their cache share and the request count. A tokens-per-second here is
// a generation speed: the engine's own per-request figure, token-weighted, over the requests of the
// range; the chart draws one dot per request and the trend is the rolling median of those dots. Only
// an engine that reports no per-request figure falls back to the 5-second samples, and the card then
// says so and calls the figure a throughput, because a mean over wall-clock time counts prefill, tool
// time and idle in. An approximate figure keeps "≈"; a range with nothing measured keeps the frame and
// says why in one sentence; an engine that reports no speed says so with its reason, never a flat line
// or a zero.
import { useMemo } from 'react';

import { TimeChart, type TimeChartSeries } from '../../components/charts/TimeChart';
import { type ZoomWindow } from '../../components/charts/zoom';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { NBSP, type MessageKey } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { EN_DASH } from '../../lib/symbols';
import { tokensShort } from '../home/homeData';
import { TTFT_APPROXIMATE as APPROXIMATE } from '../home/stripModel';
import type { SpeedIdle } from '../home/SpeedCard';
import { Figure, Figures, Legend } from './parts';
import { type LeaseGap, type RangeId, type SpeedModel } from './series';
import { spanOf, stamp, whenOf } from './time';

const IDLE_TEXT: Readonly<Record<SpeedIdle, MessageKey>> = {
  idle: 'home.speed.emptyIdle',
  loading: 'home.speed.emptyLoading',
  lent: 'home.speed.emptyLent',
  sleeping: 'home.speed.emptySleeping',
  stopped: 'home.speed.emptyStopped',
};

export const RANGE_LABEL: Readonly<Record<RangeId, MessageKey>> = {
  m5: 'activity.range.m5',
  h1: 'activity.range.h1',
  d1: 'activity.range.d1',
};

interface SpeedCardProps {
  /** The grid of the daemon's samples: the axis of the chart and the table's rows when the samples draw. */
  readonly grid: GridTimes;
  readonly figures: SpeedModel;
  readonly range: RangeId;
  /** How many requests ended in the range; `null` when the daemon keeps none. */
  readonly requests: { readonly count: number; readonly capped: boolean } | null;
  /** The engine's reason for reporting no speed, in the window's words; `null` when it reports. */
  readonly notReported: string | null;
  /** Why there is nothing to draw, when there is not. */
  readonly idle: SpeedIdle;
  /** The range is longer than the speed history the daemon keeps (one hour): the card says so. */
  readonly hourOnly?: boolean;
  readonly gaps: readonly LeaseGap[];
  readonly nowMs: number;
  /** The rolling median of the chart's values over the visible window. */
  readonly trend: readonly (number | null)[];
  /** The trend window in ms, named live in the legend. */
  readonly trendMs: number;
  /** The page's zoom, shared with the other Activity time charts. */
  readonly zoom: ZoomWindow | null;
  readonly onZoom: (zoom: ZoomWindow | null) => void;
}

/** What the card needs of the sample grid: its times, for the axis and the table. */
export interface GridTimes {
  readonly times: readonly number[];
  readonly endMs: number;
}

/** The card. */
export function SpeedCard({ grid, figures, range, requests, notReported, idle, hourOnly = false, gaps, nowMs, trend, trendMs, zoom, onZoom }: SpeedCardProps) {
  const i18n = useI18n();
  const { t, dynamic, format } = i18n;
  const decimal = (value: number): string => format.number(value, Number.isInteger(value) ? 0 : 1);
  const rangeText = dynamic(RANGE_LABEL[range]);
  const days = range === 'd1';
  const fromRequests = figures.source === 'requests';
  const hasData = figures.hasData && notReported === null;
  /** The hero, said in one line: what the number is and what it is built from. */
  const heroTip = fromRequests
    ? t('activity.speed.heroTipRequests', { count: String(figures.requests ?? 0) })
    : t('activity.speed.heroTipSamples');
  const depth = figures.depthTokens === null ? null : t('activity.speed.depth', { size: tokensShort(figures.depthTokens, format, t('unit.thousand'), t('unit.million')) });
  const summary =
    hasData && figures.average !== null
      ? fromRequests
        ? t('activity.speed.summaryRequests', {
            range: rangeText,
            average: decimal(figures.average),
            peak: decimal(figures.peak ?? figures.average),
            depth: depth ?? '',
          })
        : t('activity.speed.summary', { range: rangeText, average: decimal(figures.average), peak: decimal(figures.peak ?? figures.average) })
      : t('activity.speed.summaryIdle', { range: rangeText });
  const trendLabel = dynamic('activity.chart.trend', { window: format.duration(trendMs) });
  const seriesLabel = fromRequests ? t('activity.speed.seriesRequests') : t('activity.speed.samplesSeries');
  const times = figures.series.times.length === 0 ? grid.times : figures.series.times;
  const series = useMemo<TimeChartSeries[]>(
    () => [
      {
        id: 'decode',
        label: seriesLabel,
        values: notReported === null ? figures.series.decode : figures.series.decode.map(() => null),
        kind: 'points',
        color: 'iris',
      },
      { id: 'trend', label: trendLabel, values: trend, kind: 'line', color: 'iris' },
    ],
    [figures.series.decode, notReported, seriesLabel, trend, trendLabel],
  );
  /** The hero, with the mark that says the engine inferred its requests from samples. */
  const heroText =
    !hasData || figures.average === null
      ? EN_DASH
      : `${figures.approximate ? `${APPROXIMATE}${NBSP}` : ''}${format.number(figures.average, 0)}`;
  const promptMark = figures.promptDetail?.approximate === true ? `${APPROXIMATE}${NBSP}` : '';
  const promptText =
    figures.prompt === null
      ? null
      : `${promptMark}${format.number(figures.prompt, 0)}${NBSP}${t('activity.speed.promptUnit')}`;
  return (
    <Card className="flex flex-col" aria-labelledby="activity-speed">
      <CardHeader
        level={2}
        title={
          <span id="activity-speed">
            {t('activity.speed.title')} <span className="text-xs font-normal text-fg-3">{t('activity.speed.aside')}</span>
          </span>
        }
      />
      <CardBody className="flex min-h-0 flex-1 flex-col">
        <div className="flex flex-wrap items-baseline gap-x-2" title={heroTip}>
          <b className={hasData ? 'text-xl font-semibold tabular-nums' : 'text-xl font-semibold text-fg-3'}>{heroText}</b>
          <span className="text-fg-2">{notReported === null ? t('activity.speed.average') : t('activity.speed.notReported')}</span>
          {hasData && depth !== null ? <span className="text-fg-3">{depth}</span> : null}
        </div>
        <Figures>
          {hasData && figures.peak !== null ? <Figure label={t('activity.speed.peak')} value={decimal(Math.round(figures.peak * 10) / 10)} /> : null}
          {hasData && promptText !== null ? (
            <Figure
              label={figures.promptFromRequests ? t('activity.speed.prompt') : t('activity.speed.promptSamples')}
              value={promptText}
            />
          ) : null}
          {hasData && figures.promptDetail !== null ? (
            <Figure label={t('activity.speed.newTokens', { count: format.number(figures.promptDetail.medianNewTokens, Number.isInteger(figures.promptDetail.medianNewTokens) ? 0 : 1) })} />
          ) : null}
          {hasData && figures.promptDetail !== null ? (
            <Figure label={t('activity.speed.cacheShare', { share: `${format.number(Math.trunc(figures.promptDetail.cacheShare * 1000) / 10, 1)}${NBSP}%` })} />
          ) : null}
          {hasData && requests !== null ? (
            <Figure label={t('activity.speed.requests')} value={`${format.number(requests.count)}${requests.capped ? '+' : ''}`} />
          ) : null}
          {figures.source === 'none' && notReported === null && requests !== null ? <Figure label={t('activity.speed.noRequests')} /> : null}
        </Figures>
        <TimeChart
          className="mt-4 min-h-0"
          times={times}
          series={series}
          zoom={zoom}
          onZoom={onZoom}
          // The chart's own toolbar: the window it shows, and the words of its four buttons.
          span={zoom === null ? '' : spanOf(i18n, zoom.fromMs, zoom.toMs, nowMs)}
          zoomControls={t('activity.zoom.controls')}
          panLeftLabel={t('activity.zoom.panLeft')}
          zoomOutLabel={t('activity.zoom.out')}
          panRightLabel={t('activity.zoom.panRight')}
          resetLabel={t('activity.zoom.resetShort')}
          panHint={t('activity.zoom.panHint')}
          zoomHint={t('activity.hint.zoom')}
          syncKey="activity"
          formatValue={decimal}
          formatTick={(value, decimals) => format.number(value, decimals)}
          formatTime={(ms) => stamp(i18n, ms, nowMs, days)}
          unit={t('activity.speed.promptUnit')}
          noData={t('activity.chart.noData')}
          summary={summary}
          empty={hourOnly ? t('activity.speed.hourOnly') : (notReported ?? dynamic(IDLE_TEXT[idle]))}
          emptyAxisMax={150}
          // Zoomed, the ends name the span's own times; the range's words would say the wrong time.
          startLabel={zoom === null ? t('activity.chart.ago', { time: rangeText }) : whenOf(i18n, zoom.fromMs, nowMs)}
          endLabel={zoom === null ? t('activity.chart.now') : whenOf(i18n, zoom.toMs, nowMs)}
          table={{
            showTable: t('activity.chart.showTable'),
            showChart: t('activity.chart.showChart'),
            timeHeader: t('activity.chart.timeHeader'),
            rowLabel: (index) => stamp(i18n, times[index] ?? grid.endMs, nowMs, days),
          }}
          legend={
            <Legend
              series={trendLabel}
              swatch="bg-iris"
              samples={seriesLabel}
              gaps={hasData ? gaps : []}
              nowMs={nowMs}
              notes={requests?.capped === true ? [t('activity.speed.requestsKept')] : []}
            />
          }
          testId="speed"
        />
      </CardBody>
    </Card>
  );
}
