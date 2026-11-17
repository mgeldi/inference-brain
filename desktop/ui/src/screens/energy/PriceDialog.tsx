// The electricity price: an amount per kilowatt hour, its currency, and from when it holds. The
// background service keeps the price timeline (one price per period, so a change does not rewrite
// what an earlier month cost), and this dialog asks and reports the answer. The first price ever
// applies to everything measured so far; a later one holds from now on or, when asked, for the
// whole history; a new currency always applies to the whole history; and "Remove price" takes
// every price away after a second, explicit click. The amount is read the way the language writes
// it (a comma or a point), never guessed: a field that is not a price says what is wrong and
// nothing is saved. Opened from Activity, the Energy page, a model's page and Settings.
import { RadioGroup } from 'radix-ui';
import { useState } from 'react';
import type { ReactNode, RefObject } from 'react';

import { Button } from '../../components/ui/Button';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { Field, FieldMessage, Input } from '../../components/ui/Field';
import { Select } from '../../components/ui/Select';
import { useI18n } from '../../i18n/react';
import { dateTimeFormat } from '../../lib/intl';
import { CURRENCIES, formatAmount, parseAmount } from './price';
import { useTariff } from './useTariff';

type Applies = 'from_now' | 'whole_history';

interface PriceDialogProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** The button that opened the dialog: focus returns to it, as there is no trigger for Radix to return to. */
  readonly opener: RefObject<HTMLElement | null>;
}

/** One choice of "Applies": a round radio and its words, the second line quiet. */
function Choice({ value, disabled, children }: { readonly value: Applies; readonly disabled?: boolean; readonly children: ReactNode }) {
  return (
    <RadioGroup.Item
      value={value}
      disabled={disabled}
      className="group/choice flex items-center gap-2.5 rounded-md px-1 py-1 text-left hover:bg-hover disabled:cursor-not-allowed disabled:opacity-(--ib-disabled-opacity) disabled:hover:bg-transparent"
    >
      <span aria-hidden="true" className="grid size-3.5 flex-none place-items-center rounded-full border border-line-field group-data-[state=checked]/choice:border-iris">
        <RadioGroup.Indicator className="size-1.5 rounded-full bg-iris" />
      </span>
      {children}
    </RadioGroup.Item>
  );
}

/** The fields and the footer. Radix mounts the content when the dialog opens, so every opening starts from the price in force then. */
function PriceForm({ onClose }: { readonly onClose: () => void }) {
  const { t, locale } = useI18n();
  const price = useTariff();
  const { tariff } = price;
  const [amount, setAmount] = useState(tariff === null ? '' : formatAmount(tariff.per_kwh, locale));
  const [currency, setCurrency] = useState(tariff?.currency ?? 'EUR');
  const [applies, setApplies] = useState<Applies>('from_now');
  const [removing, setRemoving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const currencyChanged = tariff !== null && currency !== tariff.currency;
  const whole = price.isFirst || currencyChanged;
  const sent: Applies = whole ? 'whole_history' : applies;
  const entries = CURRENCIES.includes(currency) ? CURRENCIES : [currency, ...CURRENCIES];
  const date = price.since === null ? null : dateTimeFormat(locale, { day: 'numeric', month: 'short', year: 'numeric' }).format(price.since);

  const finish = (outcome: { readonly ok: boolean }): void => {
    if (outcome.ok) {
      onClose();
      return;
    }
    setMessage(t('activity.price.failed'));
    setBusy(false);
  };
  const save = (): void => {
    const parsed = parseAmount(amount);
    if (parsed === null) {
      setMessage(t('activity.price.invalid'));
      return;
    }
    setBusy(true);
    void price.save({ per_kwh: parsed, currency, applies: sent }).then(finish);
  };
  const remove = (): void => {
    if (!removing) {
      setRemoving(true);
      return;
    }
    setBusy(true);
    void price.clear().then(finish);
  };

  return (
    <>
      <DialogBody>
        <div className="grid grid-cols-[minmax(0,1fr)_auto] items-start gap-3">
          <Field label={t('activity.price.amount')} message={message ?? undefined} tone={message === null ? 'neutral' : 'error'}>
            {(control) => (
              <Input
                {...control}
                numeric
                inputMode="decimal"
                autoComplete="off"
                value={amount}
                disabled={removing}
                onChange={(event) => {
                  setAmount(event.target.value);
                  setMessage(null);
                }}
                onKeyDown={(event) => {
                  if (event.key === 'Enter' && !removing) save();
                }}
              />
            )}
          </Field>
          <Field label={t('activity.price.currency')}>
            {(control) => (
              <Select
                id={control.id}
                label={t('activity.price.currency')}
                value={currency}
                disabled={removing}
                onValueChange={setCurrency}
                entries={entries.map((code) => ({ value: code, label: code }))}
                className="min-w-[96px]"
              />
            )}
          </Field>
          <span className="col-span-2 -mt-1 text-xs text-fg-3">{t('activity.price.unit')}</span>
        </div>
        {date === null ? null : <p className="m-0 text-fg-2">{t('activity.price.since', { date })}</p>}
        {price.isFirst ? (
          <p className="m-0 text-fg-2" data-first-note>
            {t('activity.price.firstNote')}
          </p>
        ) : (
          <div className="grid gap-1.5">
            <span id="price-applies" className="font-medium">
              {t('activity.price.applies')}
            </span>
            <RadioGroup.Root
              aria-labelledby="price-applies"
              value={sent}
              disabled={removing}
              onValueChange={(next) => {
                setApplies(next === 'whole_history' ? 'whole_history' : 'from_now');
              }}
              className="grid gap-0.5"
            >
              <Choice value="from_now" disabled={currencyChanged}>
                {t('activity.price.fromNow')}
              </Choice>
              <Choice value="whole_history">{t('activity.price.whole')}</Choice>
            </RadioGroup.Root>
            {currencyChanged ? <FieldMessage>{t('activity.price.currencyNote')}</FieldMessage> : null}
          </div>
        )}
        {removing ? (
          <p className="m-0 text-warn-fg" role="status">
            {t('activity.price.removeNote')}
          </p>
        ) : null}
      </DialogBody>
      <DialogFooter
        className="justify-end"
        summary={
          price.isFirst ? undefined : (
            <Button variant={removing ? 'danger' : 'ghost'} size="sm" busy={busy && removing} disabled={busy} onClick={remove}>
              {removing ? t('activity.price.removeConfirm') : t('activity.price.remove')}
            </Button>
          )
        }
      >
        <Button variant="ghost" onClick={onClose}>
          {t('activity.price.cancel')}
        </Button>
        <Button variant="primary" busy={busy && !removing} disabled={busy || removing} onClick={save}>
          {t('activity.price.save')}
        </Button>
      </DialogFooter>
    </>
  );
}

/** The dialog. */
export function PriceDialog({ open, onOpenChange, opener }: PriceDialogProps) {
  const { t } = useI18n();
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        title={t('activity.price.title')}
        description={t('activity.price.body')}
        closeLabel={t('activity.price.close')}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          // The opener may be gone (the "Set price" button becomes "Change" once a price is kept).
          const target = opener.current?.isConnected === true ? opener.current : document.querySelector<HTMLElement>('[data-price] button');
          target?.focus();
        }}
      >
        <PriceForm
          onClose={() => {
            onOpenChange(false);
          }}
        />
      </DialogContent>
    </Dialog>
  );
}
