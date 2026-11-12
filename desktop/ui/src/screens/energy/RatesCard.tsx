// What an average answer costs, per model: the daemon's rate per million answer tokens, worked out
// from the time each model spent answering while it was measured (CPU package and GPU board), at the
// current price. Sorted from the cheapest; without a price the energy of a million tokens. A model
// that has not answered while being measured is not in the list. Each name opens the model's page.
import { Link } from 'react-router';

import type { ModelRow } from '../../api';
import type { ElectricityRate } from '../../api/energy';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { PlainPill } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { modelPath } from '../../app/routes';
import { energyText, money, rateWords } from './format';

interface RatesCardProps {
  readonly models: readonly ModelRow[];
  /** The board was read and names no energy counter (an older Windows driver): nothing can be measured. */
  readonly noCounter?: boolean;
}

interface Entry {
  readonly row: ModelRow;
  readonly rate: ElectricityRate;
}

function cost(rate: ElectricityRate): number | null {
  return rate.cost_per_million_output !== null && rate.currency !== null ? rate.cost_per_million_output : null;
}

/** The rows that have a rate, cheapest first (by the cost per million tokens, else by the energy). */
export function ratedModels(models: readonly ModelRow[]): readonly Entry[] {
  const entries = models.flatMap((row): Entry[] => {
    const rate = row.performance_history?.electricity_rate ?? null;
    return rate === null ? [] : [{ row, rate }];
  });
  return entries.sort((a, b) => (cost(a.rate) ?? a.rate.wh_per_million_output) - (cost(b.rate) ?? b.rate.wh_per_million_output));
}

/** The card. */
export function RatesCard({ models, noCounter = false }: RatesCardProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const entries = ratedModels(models);
  return (
    <Card aria-labelledby="energy-rates">
      <CardHeader
        level={2}
        title={<span id="energy-rates">{t('energy.rates.title')}</span>}
        meta={<PlainPill className="h-5">{t('activity.energy.estimate')}</PlainPill>}
      />
      <CardBody>
        {entries.length === 0 ? (
          <p className="m-0 text-fg-3">{t(noCounter ? 'energy.rates.noCounter' : 'energy.rates.empty')}</p>
        ) : (
          <>
            <p className="m-0 mb-2.5 text-xs text-fg-3">{t('energy.rates.unit')}</p>
            <ul className="m-0 grid list-none gap-2.5 p-0" data-rates>
              {entries.map(({ row, rate }) => {
                const value = cost(rate);
                const words = rateWords(rate, i18n);
                return (
                  <li key={row.key} className="grid grid-cols-[minmax(0,1fr)_auto] items-baseline gap-x-3" data-rate-of={row.key}>
                    <span className="min-w-0 [overflow-wrap:anywhere]">
                      <Link to={modelPath(row.key)} className="font-medium hover:underline">
                        {row.display_name === '' ? row.key : row.display_name}
                      </Link>
                      {words.length === 0 ? null : <span className="block text-xs text-fg-3">{words.join(`${SPACE}${MIDDLE_DOT}${SPACE}`)}</span>}
                    </span>
                    <span className="tabular-nums" data-value>
                      {value !== null && rate.currency !== null ? money(value, rate.currency, i18n) : energyText(rate.wh_per_million_output, i18n)}
                    </span>
                  </li>
                );
              })}
            </ul>
          </>
        )}
        <p className="m-0 mt-3 text-xs text-fg-3">{t('energy.rates.note')}</p>
      </CardBody>
    </Card>
  );
}
