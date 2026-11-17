// Energy: the electricity price of the cost estimate. The background service keeps it (a price
// timeline, so a change does not rewrite what an earlier month cost), which is why the terminal
// dashboard shows the same costs. This section shows the price in force and when it began, and one
// button opens the same dialog the Activity and Energy pages open (an older daemon, which keeps no
// price, is told so and offered none); a price is a dated event there
// ("from now on" or "for the whole history"), not a preference that is written when a field is left.
import { useRef, useState } from 'react';

import { Button } from '../../../components/ui/Button';
import { useI18n } from '../../../i18n/react';
import { dateTimeFormat } from '../../../lib/intl';
import { EN_DASH } from '../../../lib/symbols';
import { priceText } from '../../energy/format';
import { PriceDialog } from '../../energy/PriceDialog';
import { useTariff } from '../../energy/useTariff';
import { SetRow, SetSection } from '../layout';

export const ENERGY_ID = 'energy';

export function Energy() {
  const i18n = useI18n();
  const { t, locale } = i18n;
  const { known, supported, tariff, since } = useTariff();
  const [open, setOpen] = useState(false);
  const opener = useRef<HTMLElement | null>(null);
  const date = since === null ? null : dateTimeFormat(locale, { day: 'numeric', month: 'short', year: 'numeric' }).format(since);
  return (
    <SetSection id={ENERGY_ID} title={t('settings.energy.title')}>
      <SetRow id="energy-price" label={t('settings.energy.price')} description={t('settings.energy.priceHint')}>
        {!known ? (
          <b className="font-medium text-fg-3">{EN_DASH}</b>
        ) : !supported ? (
          <span className="text-fg-3" data-unavailable>
            {t('settings.energy.unavailable')}
          </span>
        ) : (
          <span className="flex flex-wrap items-center gap-x-3 gap-y-1" data-price>
            <b className="font-medium tabular-nums">
              {tariff === null ? EN_DASH : t('activity.energy.perKwh', { price: priceText(tariff.per_kwh, tariff.currency, i18n) })}
            </b>
            {date === null ? null : <span className="text-fg-3">{t('settings.energy.since', { date })}</span>}
            <Button
              onClick={(event) => {
                opener.current = event.currentTarget;
                setOpen(true);
              }}
            >
              {tariff === null ? t('settings.energy.setPrice') : t('settings.energy.changePrice')}
            </Button>
          </span>
        )}
      </SetRow>
      {supported ? <PriceDialog open={open} onOpenChange={setOpen} opener={opener} /> : null}
    </SetSection>
  );
}
