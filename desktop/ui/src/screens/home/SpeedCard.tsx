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
import { useState } from 'react';

import { LineChart } from '../../components/charts/LineChart';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { useI18n } from '../../i18n/react';
import { NBSP, type MessageKey } from '../../i18n';
import { EN_DASH } from '../../lib/symbols';
import type { TelemetryHistory } from '../../api';
import { tokensShort } from './homeData';
import { RANGES, availableRanges, speedOf, STALE_MS, type RangeId } from './homeData';
import { MIN_SPEED_TOKENS, promptSpeedOf, rangeSpeedOf, requestsInRange } from '../speed/speedMath';
import type { SpeedRequests } from '../speed/speedRequests';
import { TTFT_APPROXIMATE as APPROXIMATE } from './stripModel';

/** Why there is nothing to draw, when there is not. */
export type SpeedIdle = 'idle' | 'loading' | 'lent' | 'sleeping' | 'stopped';

const IDLE_TEXT: Readonly<Record<SpeedIdle, MessageKey>> = {
  idle: 'home.speed.emptyIdle',
  loading: 'home.speed.emptyLoading',
  lent: 'home.speed.emptyLent',
  sleeping: 'home.speed.emptySleeping',
  stopped: 'home.speed.emptyStopped',
};

/** A sample this fresh is "now", not "5 s ago". */
const JUST_NOW_MS = 5000;

const RANGE_LABEL: Readonly<Record<RangeId, MessageKey>> = { m5: 'home.speed.range5', h1: 'home.speed.range60' };

interface SpeedCardProps {
  /** The samples of the current launch; `null` while the model does not serve. */
  readonly history: TelemetryHistory | null;
  /** The engine's finished requests, newest first, and how many the daemon keeps at most. */
  readonly measured: SpeedRequests;
  /** The reason to show when nothing can be drawn. */
  readonly idle: SpeedIdle;
}

/** The speed card. */
export function SpeedCard({ history, measured, idle }: SpeedCardProps) {
  const { t, dynamic, format } = useI18n();
  const [chosen, setChosen] = useState<RangeId>('m5');
  const ranges = availableRanges(history);
  const range = ranges.includes(chosen) ? chosen : 'm5';
  const rangeMs = RANGES[range];
  const view = speedOf(history, rangeMs);
  const endMs = view.endMs ?? 0;
  // The range's requests: what the engine said about each of them. Where there are any with a
  // figure, they are the speed the card shows; the samples of the ring stand in only for an engine
  // that reports none, and the card then says it measures a throughput over wall-clock time.
  const inside = requestsInRange(measured.requests, endMs - rangeMs, endMs);
  // Answers too short for a speed (`MIN_SPEED_TOKENS`) give no hero figure, no average, no peak and
  // no line, by one rule (`rangeSpeedOf`): a dozen tokens are no speed of the model, and the samples
  // of the same seconds are not either.
  const spoken = rangeSpeedOf(view.times, inside);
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
  // The chart shows the same number the hero shows: the engine's speed of each request, laid on the
  // grid at the moment the request ended, a gap where none ended. Only an engine that reports no
  // per-request figure leaves the 5-second samples in the line, and the line is then named a
  // throughput, both in the table's header and in the read-out.
  const seriesKey: MessageKey = fromRequests ? 'home.speed.seriesRequests' : 'home.speed.seriesSamples';
  const seriesLabel = t(seriesKey);
  const chartValues = fromRequests ? spoken.values : view.values;
  const decimal = (value: number): string => format.rate(value);
  const age = (ms: number): string => (ms < JUST_NOW_MS ? t('unit.now') : t('home.speed.ago', { time: format.ago(ms) }));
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
  /** The hero, with the mark that says the engine inferred its requests from samples. */
  const heroText = hero === null ? EN_DASH : `${mark(decode?.approximate === true)}${format.number(hero, 0)}`;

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
          <b className={hasData || hero !== null ? 'text-display font-medium tabular-nums' : 'text-display font-medium text-fg-3'}>{heroText}</b>
          <span className="text-fg-2">{t('home.speed.unit')}</span>
          {depth === null ? null : <span className="text-fg-3">{depth}</span>}
        </div>
        <p className="m-0 mt-1 flex min-h-5 flex-wrap gap-x-4 text-fg-3">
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
        <LineChart
          className="mt-4"
          series={[{ id: 'decode', label: seriesLabel, values: chartValues }]}
          summary={summary}
          startLabel={t('home.speed.ago', { time: rangeText })}
          endLabel={t('home.speed.now')}
          formatValue={(value) => format.number(value, Number.isInteger(value) ? 0 : 1)}
          tooltip={(index) => (
            <>
              <b>{format.number(chartValues[index] ?? 0, 1)}</b> {t('home.speed.promptUnit')}{' '}
              <span className="text-fg-3">{seriesLabel}</span>
              <br />
              <span className="text-fg-3">{age(endMs - (view.times[index] ?? endMs))}</span>
            </>
          )}
          empty={dynamic(IDLE_TEXT[history === null ? idle : 'idle'])}
          emptyAxisMax={150}
          table={{
            showTable: t('home.speed.showTable'),
            showChart: t('home.speed.showChart'),
            timeHeader: t('home.speed.timeHeader'),
            rowLabel: (index) => age(endMs - (view.times[index] ?? endMs)),
          }}
        />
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
