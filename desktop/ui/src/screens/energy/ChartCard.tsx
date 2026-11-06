// The chart of the period: the cost (or the energy) of every hour, day or month, for the part of the
// PC the person picks: Total, CPU or GPU. One series in `series-3`; a bucket nothing was measured in
// has no bar and the table says so. The unit switch is there only while a price is set, because
// without one there is no cost to show.
import { useMemo, useState } from 'react';

import type { EnergyHistory } from '../../api/energy';
import { BarChart } from '../../components/charts/BarChart';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { Skeleton } from '../../components/ui/Skeleton';
import type { MessageKey } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { effectivePart, partWord, partsAvailable, PARTS, reportedPart, type Part } from '../activity/energyCardModel';
import { begun, frameValues, highest, valueOf, type Unit } from './chartData';
import { energyText, kwhText, money } from './format';
import { bucketLabel, bucketStarts, periodLabel, type Period } from './period';

const TITLE: Readonly<Record<string, MessageKey>> = {
  '1h': 'energy.chart.byHour',
  '1d': 'energy.chart.byDay',
  '1mo': 'energy.chart.byMonth',
};

const LEGEND: Readonly<Record<Unit, Readonly<Record<Part, MessageKey>>>> = {
  cost: { total: 'energy.chart.legend.cost.total', cpu: 'energy.chart.legend.cost.cpu', gpu: 'energy.chart.legend.cost.gpu' },
  energy: { total: 'energy.chart.legend.energy.total', cpu: 'energy.chart.legend.energy.cpu', gpu: 'energy.chart.legend.energy.gpu' },
};

interface ChartCardProps {
  readonly period: Period;
  readonly history: EnergyHistory | null;
}

/** The card. */
export function ChartCard({ period, history }: ChartCardProps) {
  const i18n = useI18n();
  const { t, dynamic } = i18n;
  const [chosenPart, setPart] = useState<Part>('total');
  const [chosenUnit, setUnit] = useState<Unit>('cost');
  const available = partsAvailable(history?.sources ?? null);
  const part = effectivePart(chosenPart, available);
  const currency = history?.currency ?? null;
  const unit: Unit = currency === null ? 'energy' : chosenUnit;
  const step = history === null || history.step === 'unknown' ? period.step : history.step;
  const slots = useMemo(() => bucketStarts(period, step), [period, step]);
  const values = history === null ? [] : frameValues(history, slots, part, unit);
  const labels = slots.map((start) => bucketLabel(step, start, i18n));
  const format = (value: number): string => (unit === 'cost' && currency !== null ? money(value, currency, i18n) : kwhText(value, i18n));
  // the total of a PC with no CPU sensor is the GPU alone, and the legend says so
  const legend = dynamic(LEGEND[unit][history === null ? part : reportedPart(part, history.sources)]);
  const top = highest(values);
  const total = history === null ? null : valueOf(history.totals, part, unit);
  const summary =
    history === null || top === null || total === null
      ? t('energy.chart.summaryNone', { legend, period: periodLabel(period, i18n) })
      : t('energy.chart.summary', {
          legend,
          period: periodLabel(period, i18n),
          total: unit === 'cost' && currency !== null ? money(total, currency, i18n) : energyText(total * 1000, i18n),
          peak: format(values[top] ?? 0),
          when: labels[top] ?? '',
        });
  const unavailable = t('activity.energy.part.unavailable');
  return (
    <Card aria-labelledby="energy-chart">
      <CardHeader
        level={2}
        title={<span id="energy-chart">{dynamic(TITLE[step] ?? 'energy.chart.byDay')}</span>}
        meta={
          <>
            <SegmentedControl
              size="sm"
              label={t('activity.energy.part.label')}
              value={part}
              onValueChange={setPart}
              options={PARTS.map((id) => ({
                value: id,
                label: partWord(i18n, id),
                disabled: id !== 'total' && !available[id],
                ...(id !== 'total' && !available[id] ? { hint: unavailable } : {}),
              }))}
            />
            {currency === null ? null : (
              <SegmentedControl
                size="sm"
                label={t('energy.chart.unit')}
                value={unit}
                onValueChange={setUnit}
                options={[
                  { value: 'cost', label: t('energy.chart.cost') },
                  { value: 'energy', label: t('energy.chart.energy') },
                ]}
              />
            )}
          </>
        }
      />
      <CardBody>
        {history === null ? (
          <Skeleton className="h-[176px] w-full" />
        ) : (
          <BarChart
            label={legend}
            values={values}
            summary={summary}
            startLabel={labels[0] ?? ''}
            endLabel={labels.at(-1) ?? ''}
            formatValue={format}
            tooltip={(index) => (
              <>
                <b>{format(values[index] ?? 0)}</b> <span className="text-fg-3">{labels[index] ?? ''}</span>
              </>
            )}
            empty={t('energy.chart.empty')}
            emptyAxisMax={1}
            notMeasured={t('energy.chart.notMeasured')}
            rows={begun(slots, history.now_ms)}
            table={{
              showTable: t('activity.chart.showTable'),
              showChart: t('activity.chart.showChart'),
              timeHeader: t('activity.chart.timeHeader'),
              rowLabel: (index) => labels[index] ?? '',
            }}
          />
        )}
        <p className="m-0 mt-2.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-fg-3">
          <span className="inline-flex items-center gap-1.5">
            <i aria-hidden="true" className="inline-block size-2.5 rounded-sm bg-series-3" />
            {legend}
          </span>
          <span>{t('activity.energy.legendRest')}</span>
          {history?.sources.gpu === 'power' && part !== 'cpu' ? <span>{t('activity.energy.legendGpuPower')}</span> : null}
        </p>
      </CardBody>
    </Card>
  );
}
