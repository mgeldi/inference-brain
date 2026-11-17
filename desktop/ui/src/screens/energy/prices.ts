// The price the figures of a period were made at, in words: the steps of the daemon's price timeline
// that overlap the period (`prices` of the ledger's answer), never the price in force now. A period
// in the past shows the price that applied then, and a period that holds a change of the price
// shows both: "€0.30 per kWh, from Nov 6, 2026: €0.32". Pure.
import type { EnergyHistory } from '../../api/energy';
import type { I18n } from '../../i18n';
import { dateTimeFormat } from '../../lib/intl';
import { priceText } from './format';

/** The words of the price of a period; `null` when the answer names none (no price, or no answer yet). */
export function periodPrices(history: EnergyHistory | null, i18n: I18n): string | null {
  const currency = history?.currency ?? null;
  const steps = history?.prices ?? [];
  const first = steps[0];
  if (currency === null || first === undefined) return null;
  const { t, locale } = i18n;
  const date = (ms: number): string => dateTimeFormat(locale, { day: 'numeric', month: 'short', year: 'numeric' }).format(ms);
  const price = (perKwh: number): string => priceText(perKwh, currency, i18n);
  if (steps.length === 1) {
    return first.from_ms > 0 ? t('energy.summary.priceSince', { price: price(first.per_kwh), date: date(first.from_ms) }) : t('activity.energy.perKwh', { price: price(first.per_kwh) });
  }
  const later = steps.slice(1).map((step) => t('energy.summary.priceFrom', { date: date(step.from_ms), price: price(step.per_kwh) }));
  return [t('activity.energy.perKwh', { price: price(first.per_kwh) }), ...later].join(', ');
}
