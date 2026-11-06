// The energy card: what the CPU and the GPU used over the range, as the daemon's ledger counts it.
// The part of the PC is the person's choice: Total (the default, CPU package plus GPU board), CPU or
// GPU. The hero is the cost at the electricity price (an estimate, labelled as one); without a price
// it is the energy, with one quiet line and a button to set it. The chart is a uPlot time chart of
// bars — one bar per bucket, in `series-3`: watts are a quantity that belongs to a period, and a
// bucket with no bar is one nothing was measured in. The card shares the page's zoom and cursor
// with the speed card. The card adds nothing up: every figure is a field of the ledger's answer
// (`energyCardModel.ts`). A daemon that keeps no ledger (an older one) is told in a sentence, with no
// price to set; a read that failed is an error with a way to try again, and never the same words.
import { ArrowRight, Info } from 'lucide-react';
import { useMemo, useState } from 'react';
import { useNavigate } from 'react-router';

import { TimeChart, type TimeChartSeries } from '../../components/charts/TimeChart';
import { type ZoomWindow } from '../../components/charts/zoom';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { InlineEmpty } from '../../components/ui/EmptyState';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { Skeleton } from '../../components/ui/Skeleton';
import { PlainPill } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import { ENERGY } from '../../app/routes';
import { EN_DASH, MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { NBSP } from '../../i18n';
import { priceText } from '../energy/format';
import { useTariff } from '../energy/useTariff';
import type { LedgerRead } from '../energy/useLedger';
import { effectivePart, energyCardView, overWords, partWord, partsAvailable, PARTS, type Part } from './energyCardModel';
import { Figure, Figures, Legend } from './parts';
import { type RangeId } from './series';
import { RANGE_LABEL } from './SpeedCard';
import { clockSeconds, spanOf, whenOf } from './time';

interface EnergyCardProps {
  readonly range: RangeId;
  /** The read of the ledger for the range: its answer, whether it failed, and a way to ask again. */
  readonly read: LedgerRead;
  /** Whether the daemon keeps a ledger at all: an older one does not, and the card says so. */
  readonly supported: boolean;
  readonly nowMs: number;
  readonly onEditPrice: () => void;
  /** The page's zoom, shared with the other Activity time charts. */
  readonly zoom: ZoomWindow | null;
  readonly onZoom: (zoom: ZoomWindow | null) => void;
}

function PriceLine({ onEdit }: { readonly onEdit: () => void }) {
  const i18n = useI18n();
  const { t } = i18n;
  const { tariff } = useTariff();
  return (
    <span className="inline-flex flex-wrap items-center gap-x-1.5" data-price>
      {t('activity.energy.price')}
      <b className="font-medium text-fg-2 tabular-nums">
        {tariff === null ? EN_DASH : t('activity.energy.perKwh', { price: priceText(tariff.per_kwh, tariff.currency, i18n) })}
      </b>
      <Button variant="ghost" size="sm" className="-my-1 h-5 px-1.5" onClick={onEdit}>
        {tariff === null ? t('activity.energy.setPrice') : t('activity.energy.change')}
      </Button>
    </span>
  );
}

/** The time of a bucket: to the second for minutes, to the minute for an hour, with its day for a day. */
function stampOf(i18n: ReturnType<typeof useI18n>, ms: number, nowMs: number, range: RangeId): string {
  if (range === 'm5') return clockSeconds(i18n, ms);
  return range === 'h1' ? i18n.format.clock(ms) : whenOf(i18n, ms, nowMs);
}

/** The card. */
export function EnergyCard({ range, read, supported, nowMs, onEditPrice, zoom, onZoom }: EnergyCardProps) {
  const i18n = useI18n();
  const { t, dynamic, format } = i18n;
  const navigate = useNavigate();
  const { tariff, energy } = useTariff();
  const [chosen, setChosen] = useState<Part>('total');
  const { history } = read;
  const available = partsAvailable(history?.sources ?? energy?.sources ?? null);
  const part = effectivePart(chosen, available);
  const rangeText = dynamic(RANGE_LABEL[range]);
  const view = history === null ? null : energyCardView(history, part, tariff, range, i18n);
  const watts = (value: number): string => format.number(value, 0);
  const unavailableHint = t('activity.energy.part.unavailable');
  const series = useMemo<TimeChartSeries[]>(
    () => (view === null ? [] : [{ id: 'power', label: `${t('activity.energy.series')}${NBSP}(${t('activity.energy.watt')})`, values: view.values, kind: 'bars', color: 'series-3' }]),
    [view, t],
  );
  const legend = (
    <Legend
      series={view === null ? dynamic('activity.energy.legend.total') : dynamic(view.legend)}
      swatch="bg-series-3"
      gaps={[]}
      nowMs={nowMs}
      notes={[
        t('activity.energy.legendRest'),
        ...(view?.gpuPower === true ? [t('activity.energy.legendGpuPower')] : []),
        ...(view?.gaps === true ? [t('activity.energy.legendGaps')] : []),
      ]}
    />
  );
  return (
    <Card className="flex flex-col" aria-labelledby="activity-energy">
      <CardHeader
        level={2}
        title={<span id="activity-energy">{t('activity.energy.title')}</span>}
        meta={
          !supported ? undefined : (
          <SegmentedControl
            size="sm"
            label={t('activity.energy.part.label')}
            value={part}
            onValueChange={setChosen}
            options={PARTS.map((id) => ({
              value: id,
              label: partWord(i18n, id),
              disabled: id !== 'total' && !available[id],
              ...(id !== 'total' && !available[id] ? { hint: unavailableHint } : {}),
            }))}
          />
          )
        }
      />
      <CardBody className="flex min-h-0 flex-1 flex-col">
        {!supported ? (
          <div data-unavailable>
            <InlineEmpty className="min-h-[200px]">{t('activity.energy.unavailable')}</InlineEmpty>
          </div>
        ) : read.failed ? (
          <div className="grid min-h-[200px] place-items-center text-center" role="alert" data-failed>
            <div className="grid justify-items-center gap-2.5">
              <p className="m-0 max-w-[36ch] text-fg-2">{t('activity.energy.failed')}</p>
              <Button size="sm" onClick={read.retry}>
                {t('activity.energy.retry')}
              </Button>
            </div>
          </div>
        ) : (
          <>
            <div className="flex flex-wrap items-baseline gap-x-2">
              {view?.hero == null ? (
                <b className="text-xl font-semibold text-fg-3">{EN_DASH}</b>
              ) : view.hero.kind === 'cost' ? (
                <b className="text-xl font-semibold tabular-nums" data-cost>
                  {view.hero.text}
                </b>
              ) : (
                <b className="text-xl font-semibold tabular-nums" data-kwh>
                  {view.hero.text}
                </b>
              )}
              {view?.estimate === true ? <PlainPill className="h-5 self-center">{t('activity.energy.estimate')}</PlainPill> : null}
              <span className="text-fg-2">{view === null ? overWords(i18n, range) : view.over}</span>
            </div>
            {view?.kwh == null && view?.detail == null ? null : (
              <p className="m-0 mt-0.5 text-fg-2 tabular-nums">
                {view.kwh === null ? null : <span data-kwh>{view.kwh}</span>}
                {view.kwh !== null && view.detail !== null ? (
                  <>
                    {SPACE}
                    {MIDDLE_DOT}
                    {SPACE}
                  </>
                ) : null}
                {view.detail}
              </p>
            )}
            <Figures>
              {view?.meanW == null ? null : <Figure label={t('activity.energy.mean')} value={`${watts(view.meanW)}${NBSP}${t('activity.energy.watt')}`} />}
              {view?.peakW == null ? null : <Figure label={t('activity.energy.peak')} value={`${watts(view.peakW)}${NBSP}${t('activity.energy.watt')}`} />}
              <PriceLine onEdit={onEditPrice} />
            </Figures>
            {view?.notes.map((note) => (
              <p key={note} className="m-0 mt-1.5 flex gap-2 text-xs text-fg-3">
                <Info aria-hidden="true" size={14} className="mt-0.5 flex-none" />
                <span>{dynamic(note)}</span>
              </p>
            ))}
            {view === null ? (
              <Skeleton className="mt-4 h-[176px] w-full" />
            ) : (
              <TimeChart
                className="mt-4 min-h-0"
                times={view.times}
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
                formatValue={watts}
                formatTick={(value, decimals) => format.number(value, decimals)}
                formatTime={(ms) => stampOf(i18n, ms, nowMs, range)}
                unit={t('activity.energy.watt')}
                noData={t('activity.chart.noData')}
                summary={view.summary}
                empty={t('activity.energy.empty')}
                emptyAxisMax={300}
                // Zoomed, the ends name the span's own times; the range's words would say the wrong time.
                startLabel={zoom === null ? t('activity.chart.ago', { time: rangeText }) : whenOf(i18n, zoom.fromMs, nowMs)}
                endLabel={zoom === null ? t('activity.chart.now') : whenOf(i18n, zoom.toMs, nowMs)}
                table={{
                  showTable: t('activity.chart.showTable'),
                  showChart: t('activity.chart.showChart'),
                  timeHeader: t('activity.chart.timeHeader'),
                  rowLabel: (index) => stampOf(i18n, view.times[index] ?? nowMs, nowMs, range),
                }}
                legend={legend}
                testId="energy"
              />
            )}
            {view === null ? legend : null}
            <div className="mt-2 flex justify-end">
              <Button
                variant="ghost"
                size="sm"
                icon={ArrowRight}
                onClick={() => {
                  void navigate(ENERGY.path);
                }}
              >
                {t('activity.energy.history')}
              </Button>
            </div>
          </>
        )}
      </CardBody>
    </Card>
  );
}
