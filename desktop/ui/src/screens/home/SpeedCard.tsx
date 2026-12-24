// The answer-speed card: one hero figure (the decode speed of the range) with its peak, its context
// depth, the real prefill speed of the new part of the prompts, the middle of those new parts, their
// cache share and the request count, and the chart of the last minutes. A tokens-per-second here is a
// generation speed: the engine's own per-request figure, token-weighted over the requests that ended
// in the range; only an engine that reports none falls back to the 5-second samples of its newest
// answer (`homeData.latestOf`), and the
// line of the chart is the same account: one value per request at the time it ended, gaps where
// none ended, and the samples only where an engine reports no request figure, named as a throughput then. The ranges offered are the ones the
// data can fill (the history is one hour of the current launch). While the model cannot answer the
// frame stays and one sentence says why; there is never a flat line or a zero standing in for data.
import { Suspense, lazy, useMemo, useState } from 'react';

import { trendWindowMs } from '../../components/charts/trend';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { RollingNumber } from '../../components/ui/RollingNumber';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { useI18n } from '../../i18n/react';
import { NBSP, type MessageKey } from '../../i18n';
import { EN_DASH } from '../../lib/symbols';
import type { TelemetryHistory } from '../../api';
import { tokensShort } from './homeData';
import { RANGES, availableRanges, speedOf, STALE_MS, type RangeId } from './homeData';
import { Running } from '../activity/parts';
import { sampledSpeeds, speedLineOf, type RunningNow } from '../speed/speedLine';
import { MIN_SPEED_TOKENS, promptSpeedOf, rangeSpeedOf, requestSeriesOf, requestsInRange } from '../speed/speedMath';
import type { SpeedRequests } from '../speed/speedRequests';
import { TTFT_APPROXIMATE as APPROXIMATE } from './stripModel';

/** The chart's code (uPlot) loads apart from the window's first script; the card keeps its place. */
const SpeedChart = lazy(async () => ({ default: (await import('../speed/SpeedChart')).SpeedChart }));

/** Why there is nothing to draw, when there is not. */
export type SpeedIdle = 'idle' | 'loading' | 'lent' | 'sleeping' | 'stopped';

const IDLE_TEXT: Readonly<Record<SpeedIdle, MessageKey>> = {
  idle: 'home.speed.emptyIdle',
  loading: 'home.speed.emptyLoading',
  lent: 'home.speed.emptyLent',
  sleeping: 'home.speed.emptySleeping',
  stopped: 'home.speed.emptyStopped',
};

const RANGE_LABEL: Readonly<Record<RangeId, MessageKey>> = { m5: 'home.speed.range5', h1: 'home.speed.range60' };

interface SpeedCardProps {
  /** The samples of the current launch; `null` while the model does not serve. */
  readonly history: TelemetryHistory | null;
  /** The engine's finished requests, newest first, and how many the daemon keeps at most. */
  readonly measured: SpeedRequests;
  /** The reason to show when nothing can be drawn. */
  readonly idle: SpeedIdle;
  /** What the model does with a request now; `null` while none runs. */
  readonly running: RunningNow | null;
  readonly nowMs: number;
}

/** The speed card. */
export function SpeedCard({ history, measured, idle, running, nowMs }: SpeedCardProps) {
  const { t, dynamic, format } = useI18n();
  const [chosen, setChosen] = useState<RangeId>('m5');
  const ranges = availableRanges(history);
  const range = ranges.includes(chosen) ? chosen : 'm5';
  const rangeMs = RANGES[range];
  const view = useMemo(() => speedOf(history, rangeMs), [history, rangeMs]);
  // An answer that ended after the newest sample is in the range too: it shows the second it is told.
  const endMs = Math.max(view.endMs ?? 0, nowMs);
  const fromMs = endMs - rangeMs;
  // The range's requests: what the engine said about each of them. Where there are any with a
  // figure, they are the speed the card shows; the samples of the ring stand in only for an engine
  // that reports none, and the card then says it measures a throughput over wall-clock time.
  const answers = useMemo(() => requestSeriesOf(measured.requests, fromMs, endMs), [measured, fromMs, endMs]);
  const inside = answers.requests;
  // Answers too short for a speed (`MIN_SPEED_TOKENS`) give no hero figure, no average, no peak and
  // no line, by one rule (`rangeSpeedOf`): a dozen tokens are no speed of the model, and the samples
  // of the same seconds are not either.
  const spoken = rangeSpeedOf(inside);
  const decode = spoken.decode;
  const fromRequests = spoken.answered;
  const prompt = promptSpeedOf(inside);
  const hasData = fromRequests || view.values.some((value) => value !== null);
  const hero = fromRequests ? (decode?.tps ?? null) : (view.latest?.value ?? null);
  const average = fromRequests ? (decode?.tps ?? null) : view.average;
  const peak = !fromRequests
    ? view.peak
    : decode === null
      ? null
      : Math.max(...inside.flatMap((request) => (request.decode_tps === null ? [] : [request.decode_tps])));
  const kept = history === null ? null : requestsOf(measured, endMs, rangeMs);
  // The chart is Activity's: one dot per request at the speed the hero is made of, and the trend
  // through them. Only an engine that reports no per-request figure leaves the 5-second samples as
  // the dots, and they are then named a throughput, in the legend and in the read-out.
  const seriesLabel = t(fromRequests ? 'activity.speed.seriesRequests' : 'activity.speed.samplesSeries');
  const trendMs = trendWindowMs(rangeMs);
  const drawn = !fromRequests || decode !== null;
  const line = useMemo(() => {
    if (!drawn) return speedLineOf({ times: [], decode: [] }, [], trendMs);
    if (!fromRequests) return speedLineOf({ times: view.times, decode: view.values }, [], trendMs);
    return speedLineOf(answers, sampledSpeeds(history, fromMs, endMs), trendMs);
  }, [drawn, fromRequests, answers, view, history, fromMs, endMs, trendMs]);
  const decimal = (value: number): string => format.rate(value);
  const latestAtMs = view.latest === null ? endMs : view.latest.atMs;
  const stale = !fromRequests && view.latest !== null && endMs - latestAtMs > STALE_MS;
  const rangeText = format.duration(rangeMs);
  const depth = decode === null ? null : t('home.speed.depth', { size: tokensShort(decode.depthTokens, format, t('unit.thousand'), t('unit.million')) });
  const mark = (approximate: boolean): string => (approximate ? `${APPROXIMATE}${NBSP}` : '');
  /** A summary never reads "no number": the hero answers for an average the range does not have. */
  const averageNumber = average ?? hero ?? 0;
  const peakNumber = peak ?? hero ?? 0;

  const summary =
    hero === null || !hasData
      ? t('home.speed.summaryIdle', { range: rangeText })
      : fromRequests
        ? t('home.speed.summaryRequests', {
            range: rangeText,
            average: decimal(averageNumber),
            peak: decimal(peakNumber),
            depth: depth ?? '',
            series: seriesLabel,
          })
        : t('home.speed.summary', {
            range: rangeText,
            now: decimal(hero),
            average: decimal(averageNumber),
            peak: decimal(peakNumber),
            series: seriesLabel,
          });
  const promptAverage = prompt === null ? view.promptAverage : prompt.tps;

  return (
    <Card aria-labelledby="home-speed">
      <CardHeader
        level={2}
        title={
          <span id="home-speed">
            {t('home.speed.title')} <span className="text-xs font-normal text-fg-3">{t('home.speed.aside')}</span>
          </span>
        }
        meta={
          ranges.length > 1 ? (
            <SegmentedControl
              size="sm"
              label={t('home.speed.range')}
              value={range}
              onValueChange={setChosen}
              options={ranges.map((id) => ({ value: id, label: dynamic(RANGE_LABEL[id]) }))}
            />
          ) : undefined
        }
      />
      <CardBody>
        <div
          className="flex flex-wrap items-baseline gap-x-2"
          title={
            decode !== null
              ? t('home.speed.heroTipRequests', { count: String(decode.requests) })
              : fromRequests
                ? t('home.speed.heroTipShort', { count: format.number(MIN_SPEED_TOKENS) })
                : t('home.speed.heroTipSamples')
          }
        >
          <b className={hasData || hero !== null ? 'text-display font-medium tabular-nums' : 'text-display font-medium text-fg-3'}>
            {/* With the mark that says the engine inferred its requests from samples. */}
            {hero === null ? EN_DASH : <RollingNumber value={hero} format={(value) => `${mark(decode?.approximate === true)}${format.number(value, 0)}`} />}
          </b>
          <span className="text-fg-2">{t('home.speed.unit')}</span>
          {depth === null ? null : <span className="text-fg-3">{depth}</span>}
        </div>
        <p className="m-0 mt-1 flex min-h-5 flex-wrap gap-x-4 text-fg-3">
          <Running now={running} />
          {stale ? <Figure label={t('home.speed.lastMeasured', { time: format.ago(endMs - latestAtMs) })} /> : null}
          {hasData && average !== null ? <Figure label={t('home.speed.average')} value={decimal(Math.round(average * 10) / 10)} /> : null}
          {hasData && peak !== null ? <Figure label={t('home.speed.peak')} value={decimal(Math.round(peak * 10) / 10)} /> : null}
          {/* The requests measured in the range, not the port's count of the hour the strip above shows. */}
          {hasData && kept !== null ? (
            <Figure label={t('home.speed.requests')} tip={t('home.speed.requestsTip')} value={`${format.number(kept.count)}${kept.capped ? '+' : ''}`} />
          ) : null}
          {hasData && promptAverage !== null ? (
            <Figure
              label={prompt === null ? t('home.speed.prompt') : t('home.speed.promptReal')}
              value={`${prompt === null ? '' : mark(prompt.approximate)}${format.number(promptAverage, 0)}${NBSP}${t('home.speed.promptUnit')}`}
            />
          ) : null}
          {prompt === null ? null : (
            <Figure label={t('home.speed.newTokens', { count: format.number(prompt.medianNewTokens, Number.isInteger(prompt.medianNewTokens) ? 0 : 1) })} />
          )}
          {prompt === null ? null : (
            <Figure label={t('home.speed.cacheShare', { share: `${format.number(Math.trunc(prompt.cacheShare * 1000) / 10, 1)}${NBSP}%` })} />
          )}
        </p>
        <Suspense fallback={<div className="mt-4 min-h-[250px]" />}>
          <SpeedChart
            line={line}
            dotsLabel={seriesLabel}
            trendMs={trendMs}
            spanMs={rangeMs}
            rangeText={rangeText}
            running={running?.speed ?? null}
            summary={summary}
            empty={dynamic(IDLE_TEXT[history === null ? idle : 'idle'])}
            nowMs={nowMs}
          />
        </Suspense>
      </CardBody>
    </Card>
  );
}

/** How many of the engine's requests ended inside the range, and whether its list is at the cap. */
/** How many of the engine's requests ended inside the range, and whether the daemon's lists are full. */
function requestsOf(
  measured: SpeedRequests,
  endMs: number,
  rangeMs: number,
): { readonly count: number; readonly capped: boolean } | null {
  if (measured.requests.length === 0) return null;
  const count = requestsInRange(measured.requests, endMs - rangeMs, endMs).length;
  return { count, capped: measured.requests.length >= measured.cap && count === measured.requests.length };
}

/** `Average 112.6`: a label and its number, the number a step stronger. */
function Figure({ label, value, tip }: { readonly label: string; readonly value?: string; readonly tip?: string }) {
  return (
    <span className="inline-flex gap-1" title={tip}>
      {label}
      {value === undefined ? null : <b className="font-medium text-fg-2 tabular-nums">{value}</b>}
    </span>
  );
}
