// The electricity cost of a model: what a million answer tokens of it cost, as the daemon worked it
// out from the energy its answers used (CPU package and GPU board, only the time spent answering)
// at its current price. The card shows the daemon's figure and its qualifiers; it computes nothing.
// A model that has not answered while being measured has no figure and says when one appears, or,
// on a PC whose driver reports no energy counter, that none can (the Energy page's words) in the
// Expert view, while the Simple view has no card then;
// without a price the card shows the energy of a million tokens and offers to set one.
import { memo, useRef, useState } from 'react';

import type { ModelRow } from '../../api';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { PlainPill } from '../../components/ui/Tag';
import { useAppState } from '../../app/AppContext';
import { useI18n } from '../../i18n/react';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { energyText, money, noEnergyCounter, rateQualifiers } from '../energy/format';
import { PriceDialog } from '../energy/PriceDialog';

/** The card, for the row of the model the page is about; `plain` is the page's Simple view. */
export const CostCard = memo(function CostCard({ row, plain = false }: { readonly row: ModelRow; readonly plain?: boolean }) {
  const i18n = useI18n();
  const { t } = i18n;
  const rate = row.performance_history?.electricity_rate ?? null;
  const cost = rate?.cost_per_million_output ?? null;
  const currency = rate?.currency ?? null;
  const priced = cost !== null && currency !== null;
  const noCounter = useAppState((state) => noEnergyCounter(state.dashboard?.gpu));
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLElement | null>(null);
  const words =
    rate === null
      ? []
      : [t(rate.basis === 'gpu' ? 'modelDetail.cost.basis.gpu' : 'modelDetail.cost.basis.both'), ...rateQualifiers(rate, i18n)];
  // The Simple view says no sentence that only excuses a figure the PC cannot have.
  if (rate === null && noCounter && plain) return null;
  return (
    <Card aria-label={t('modelDetail.cost.title')} data-cost-card>
      <div className="grid gap-1 p-4">
        <div className="flex items-center gap-2">
          <span className="text-xs text-fg-3">{t('modelDetail.cost.title')}</span>
          {rate === null ? null : <PlainPill className="ml-auto h-5">{t('modelDetail.cost.estimate')}</PlainPill>}
        </div>
        {rate === null ? (
          <p className="m-0 text-fg-2">{t(noCounter ? 'energy.rates.noCounter' : 'modelDetail.cost.none')}</p>
        ) : (
          <>
            <b className="text-xl font-semibold tabular-nums" data-rate>
              {priced
                ? t('modelDetail.cost.value', { cost: money(cost, currency, i18n) })
                : t('modelDetail.cost.energy', { energy: energyText(rate.wh_per_million_output, i18n) })}
            </b>
            <span className="text-fg-2">{words.join(`${SPACE}${MIDDLE_DOT}${SPACE}`)}</span>
            {priced ? null : <span className="text-fg-3">{t('modelDetail.cost.noPrice')}</span>}
            <span className="text-xs text-fg-3">{t('modelDetail.cost.note')}</span>
            {priced ? null : (
              <div className="mt-1.5 flex" data-price>
                <Button
                  size="sm"
                  onClick={(event) => {
                    opener.current = event.currentTarget;
                    setOpen(true);
                  }}
                >
                  {t('modelDetail.cost.setPrice')}
                </Button>
              </div>
            )}
          </>
        )}
      </div>
      <PriceDialog open={open} onOpenChange={setOpen} opener={opener} />
    </Card>
  );
});
