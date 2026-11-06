// The electricity price the setup asks for on its last step: a field for what a kilowatt hour costs,
// "Save" and "Later". It stands only while no price is set and only where the background service can
// keep one, and saving sends exactly the action the Settings → Energy dialog sends (the first price
// holds for the whole history). "Later" leaves the step alone; the step's own primary button stays
// the way out of the setup, so nothing here takes a person away from a step they are reading.
import { useState } from 'react';

import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Field, Input } from '../../components/ui/Field';
import { useI18n } from '../../i18n/react';
import { useTariff } from '../energy/useTariff';
import { FIRST_CURRENCY, priceEdit, showsPriceCard } from './priceCardModel';

/** The card, or nothing where it has no question to ask. */
export function PriceCard() {
  const { t } = useI18n();
  const tariff = useTariff();
  const [amount, setAmount] = useState('');
  const [later, setLater] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  if (!showsPriceCard({ supported: tariff.supported, tariff: tariff.tariff, later })) return null;

  const save = (): void => {
    const edit = priceEdit(amount, FIRST_CURRENCY);
    if (edit === null) {
      setMessage(t('activity.price.invalid'));
      return;
    }
    setMessage(null);
    setBusy(true);
    void tariff.save(edit).then((outcome) => {
      // A price that arrived leaves the card; the daemon's own refusal is said under the field.
      if (outcome.ok) return;
      setBusy(false);
      setMessage(t('activity.price.failed'));
    });
  };

  return (
    <Card aria-label={t('activity.price.title')} className="mt-4" data-price-card>
      <CardHeader title={t('activity.price.title')} meta={t('activity.price.unit')} />
      <CardBody>
        <div className="grid gap-3">
          <p className="m-0 max-w-[72ch] text-fg-2">{t('wizard.price.hint')}</p>
          <div className="flex flex-wrap items-end gap-3">
            <Field
              label={t('activity.price.amount')}
              hint={`${t('activity.price.unit')} · ${FIRST_CURRENCY}`}
              message={message ?? undefined}
              tone={message === null ? 'neutral' : 'error'}
              className="w-[200px]"
            >
              {(control) => (
                <Input
                  {...control}
                  numeric
                  inputMode="decimal"
                  autoComplete="off"
                  spellCheck={false}
                  value={amount}
                  disabled={busy}
                  onChange={(event) => {
                    setAmount(event.target.value);
                    setMessage(null);
                  }}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') {
                      event.preventDefault();
                      save();
                    }
                  }}
                />
              )}
            </Field>
            <div className="flex flex-wrap items-center gap-2 pb-1">
              <Button variant="primary" busy={busy} disabled={busy} onClick={save}>
                {t('activity.price.save')}
              </Button>
              <Button
                variant="ghost"
                disabled={busy}
                onClick={() => {
                  setLater(true);
                }}
              >
                {t('wizard.price.later')}
              </Button>
            </div>
          </div>
        </div>
      </CardBody>
    </Card>
  );
}
