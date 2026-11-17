// The summary of the period: Total, CPU and GPU as three columns of hero numbers, the cost above
// the energy when there is a price (and the energy alone when there is not), how much of the period
// was measured, and the electricity price the figures were made at (a period in the past shows the
// price of that time, from the daemon's own timeline, and one that holds a change shows both). A part
// this PC does not report says so instead of showing a zero, and is not called "not measured". Every figure is a field of the ledger's answer; nothing is added up
// here.
import { Info } from 'lucide-react';

import type { EnergyHistory } from '../../api/energy';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { PlainPill } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { dateTimeFormat } from '../../lib/intl';
import { EN_DASH } from '../../lib/symbols';
import { reports, sourceNote, type Part } from '../activity/energyCardModel';
import { energyText, money, priceText } from './format';
import type { TariffInForce } from './tariff';
import { periodLabel, type Period } from './period';
import { periodPrices } from './prices';
import { useTariff } from './useTariff';

const COLUMNS = ['total', 'cpu', 'gpu'] as const satisfies readonly Part[];

interface SummaryCardProps {
  readonly period: Period;
  /** The ledger's answer for the period; `null` until it has come. */
  readonly history: EnergyHistory | null;
  readonly onEditPrice: () => void;
}

function figureOf(history: EnergyHistory, part: Part): { readonly wh: number | null; readonly cost: number | null } {
  const { totals } = history;
  return {
    total: { wh: totals.total_wh, cost: totals.total_cost },
    cpu: { wh: totals.cpu_wh, cost: totals.cpu_cost },
    gpu: { wh: totals.gpu_wh, cost: totals.gpu_cost },
  }[part];
}

/** While the answer is unread: the price in force now, with its date when it has one. */
function currentPrice(tariff: TariffInForce | null, since: number | null, i18n: I18n): string | null {
  if (tariff === null) return null;
  const price = priceText(tariff.per_kwh, tariff.currency, i18n);
  if (since === null) return i18n.t('activity.energy.perKwh', { price });
  const date = dateTimeFormat(i18n.locale, { day: 'numeric', month: 'short', year: 'numeric' }).format(since);
  return i18n.t('energy.summary.priceSince', { price, date });
}

/** The card. */
export function SummaryCard({ period, history, onEditPrice }: SummaryCardProps) {
  const i18n = useI18n();
  const { t, dynamic, format } = i18n;
  const { tariff, since } = useTariff();
  const currency = history?.currency ?? null;
  const priced = currency !== null;
  const totals = history?.totals;
  const none = totals?.recorded_s === 0;
  const coverage =
    totals === undefined || totals.recorded_s === 0 || totals.recorded_s >= 0.99 * totals.span_s
      ? null
      : t('energy.summary.covered', { measured: format.duration(totals.recorded_s * 1000), span: format.duration(totals.span_s * 1000) });
  // the price the figures were made at: the steps of the period, never the price in force now
  const priceWords = history === null ? currentPrice(tariff, since, i18n) : periodPrices(history, i18n);
  const note = history === null ? null : sourceNote(history.sources, 'total');
  return (
    <Card aria-labelledby="energy-summary">
      <CardHeader
        level={2}
        title={<span id="energy-summary">{periodLabel(period, i18n)}</span>}
        meta={priced ? <PlainPill className="h-5">{t('activity.energy.estimate')}</PlainPill> : null}
      />
      <CardBody>
        <div className="grid grid-cols-3 gap-4 max-[699px]:grid-cols-1">
          {COLUMNS.map((part) => {
            const figure = history === null ? null : figureOf(history, part);
            return (
              <div key={part} data-figure={part} className="min-w-0">
                <span className="text-fg-3">{t(`energy.summary.${part}`)}</span>
                {figure === null ? (
                  <b className="mt-0.5 block text-xl font-semibold text-fg-3">{EN_DASH}</b>
                ) : figure.wh === null ? (
                  <b className="mt-0.5 block text-xl font-semibold text-fg-3">{EN_DASH}</b>
                ) : currency !== null && figure.cost !== null ? (
                  <>
                    <b className="mt-0.5 block text-xl font-semibold tabular-nums" data-cost>
                      {money(figure.cost, currency, i18n)}
                    </b>
                    <span className="block text-fg-2 tabular-nums" data-kwh>
                      {energyText(figure.wh, i18n)}
                    </span>
                  </>
                ) : (
                  <b className="mt-0.5 block text-xl font-semibold tabular-nums" data-kwh>
                    {energyText(figure.wh, i18n)}
                  </b>
                )}
                {figure?.wh === null && history !== null ? (
                  <span className="block text-xs text-fg-3" data-state={reports(history.sources, part) ? 'not-measured' : 'not-reported'}>
                    {reports(history.sources, part) ? t('energy.chart.notMeasured') : t('activity.energy.part.unavailable')}
                  </span>
                ) : null}
              </div>
            );
          })}
        </div>
        {note === null ? null : (
          <p className="m-0 mt-3 flex gap-2 text-xs text-fg-3" data-note>
            <Info aria-hidden="true" size={14} className="mt-0.5 flex-none" />
            <span>{dynamic(note)}</span>
          </p>
        )}
        {none && note !== 'activity.energy.noSource' ? (
          <p className="m-0 mt-3 text-fg-3">{t('energy.summary.none')}</p>
        ) : coverage === null ? null : (
          <p className="m-0 mt-3 text-fg-3" data-coverage>
            {coverage}
          </p>
        )}
        <p className="m-0 mt-3 flex flex-wrap items-center gap-x-1.5 text-fg-3" data-price>
          {t('energy.summary.price')}
          <b className="font-medium text-fg-2 tabular-nums" data-period-price>
            {priceWords ?? EN_DASH}
          </b>
          <Button variant="ghost" size="sm" className="-my-1 h-5 px-1.5" onClick={onEditPrice}>
            {tariff === null ? t('activity.energy.setPrice') : t('activity.energy.change')}
          </Button>
        </p>
        {tariff === null ? <p className="m-0 mt-1 text-xs text-fg-3">{t('energy.summary.noPrice')}</p> : null}
      </CardBody>
    </Card>
  );
}
