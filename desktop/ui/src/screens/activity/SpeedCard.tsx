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
import type { Zooming } from '../../components/charts/TimeChart';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { RollingNumber } from '../../components/ui/RollingNumber';
import { NBSP, type MessageKey } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { EN_DASH } from '../../lib/symbols';
import { tokensShort } from '../home/homeData';
import { TTFT_APPROXIMATE as APPROXIMATE } from '../home/stripModel';
import type { SpeedIdle } from '../home/SpeedCard';
import { SpeedChart } from '../speed/SpeedChart';
import type { RunningNow, SpeedLine } from '../speed/speedLine';
import { Figure, Figures, Running } from './parts';
import { RANGE_MS, type LeaseGap, type RangeId, type SpeedModel } from './series';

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
  /** The dots and the trend through them. */
  readonly line: SpeedLine;
  /** The speed of the answer that is written now; `null` while none is. */
  readonly running: RunningNow | null;
  /** The trend window in ms, named live in the legend. */
  readonly trendMs: number;
  /** The page's zoom, shared with the other Activity time charts. */
  readonly zooming: Zooming;
}

const NO_LINE: SpeedLine = { times: [], dots: [], trend: [] };

/** The card. */
export function SpeedCard({ figures, range, requests, notReported, idle, hourOnly = false, gaps, nowMs, line, running, trendMs, zooming }: SpeedCardProps) {
  const { t, dynamic, format } = useI18n();
  const decimal = (value: number): string => format.number(value, Number.isInteger(value) ? 0 : 1);
  const rangeText = dynamic(RANGE_LABEL[range]);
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
  const seriesLabel = fromRequests ? t('activity.speed.seriesRequests') : t('activity.speed.samplesSeries');
  /** The mark that says the engine inferred its requests from samples. */
  const heroMark = figures.approximate ? `${APPROXIMATE}${NBSP}` : '';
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
          <b className={hasData ? 'text-xl font-semibold tabular-nums' : 'text-xl font-semibold text-fg-3'}>
            {!hasData || figures.average === null ? EN_DASH : <RollingNumber value={figures.average} format={(value) => `${heroMark}${format.number(value, 0)}`} />}
          </b>
          <span className="text-fg-2">{notReported === null ? t('activity.speed.average') : t('activity.speed.notReported')}</span>
          {hasData && depth !== null ? <span className="text-fg-3">{depth}</span> : null}
        </div>
        <Figures>
          <Running now={notReported === null ? running : null} />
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
        <SpeedChart
          line={notReported === null ? line : NO_LINE}
          dotsLabel={seriesLabel}
          trendMs={trendMs}
          spanMs={RANGE_MS[range]}
          rangeText={rangeText}
          running={notReported === null ? (running?.speed ?? null) : null}
          summary={summary}
          empty={hourOnly ? t('activity.speed.hourOnly') : (notReported ?? dynamic(IDLE_TEXT[idle]))}
          nowMs={nowMs}
          zooming={zooming}
          gaps={hasData ? gaps : []}
          notes={requests?.capped === true ? [t('activity.speed.requestsKept')] : []}
        />
      </CardBody>
    </Card>
  );
}
