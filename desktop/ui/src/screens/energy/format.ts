// How the energy screens write what the daemon's ledger measured and priced: kilowatt hours as a
// meter reads them, money in the price's currency with the cents a small amount needs, and the
// qualifiers of a per-model rate ("GPU only", "62 % measured", "few answers so far"). Pure: every
// number is a field of the daemon's documents, and this only formats it; nothing is worked out here.
import type { ElectricityRate } from '../../api/energy';
import { NBSP, type I18n } from '../../i18n';
import { numberFormat } from '../../lib/intl';
import { LESS_THAN } from '../../lib/symbols';

/** The digits of a kilowatt hour: three under 1, two under 10 and one above, as a meter reads, chosen after rounding (9.996 is 10.0, not 10.00). */
function kwhDigits(kwh: number): number {
  const pick = (value: number): number => (value >= 10 ? 1 : value >= 1 ? 2 : 3);
  const first = pick(kwh);
  return pick(Number(kwh.toFixed(first)));
}

/**
 * Whether the graphics driver of this PC reports no energy counter: the board is read, and states no
 * cumulative energy. Then no answer's energy can be measured here, and every screen that would show a
 * per-answer figure says so in the same words (`energy.rates.noCounter`) — the Energy page and the
 * model page alike.
 */
export function noEnergyCounter(gpu: { readonly available: boolean; readonly has_energy_counter: boolean } | null | undefined): boolean {
  return gpu?.available === true && !gpu.has_energy_counter;
}

/** A quantity of energy: three digits under 1 kWh, two under 10 and one above, as a meter reads. */
export function kwhText(kwh: number, i18n: I18n): string {
  return i18n.format.number(kwh, kwhDigits(kwh));
}

/**
 * A quantity of energy given in watt hours, as kWh with its unit: `0.118 kWh`. An amount too small
 * for three digits is `< 0.001 kWh`, never `0.000 kWh`, which would read as nothing.
 */
export function energyText(wh: number, i18n: I18n): string {
  const kwh = wh / 1000;
  const unit = i18n.t('activity.energy.kwh');
  if (kwh > 0 && Math.round(kwh * 1000) === 0) return `${LESS_THAN}${NBSP}${i18n.format.number(0.001, 3)}${NBSP}${unit}`;
  return `${kwhText(kwh, i18n)}${NBSP}${unit}`;
}

/** The decimals the currency has by its own custom (2 for the euro, 0 for the yen, 3 for the dinar); 2 for a code `Intl` refuses. */
function currencyDigits(currency: string, locale: string): number {
  try {
    return numberFormat(locale, { style: 'currency', currency }).resolvedOptions().maximumFractionDigits ?? 2;
  } catch {
    return 2;
  }
}

function currencyText(amount: number, currency: string, locale: string, digits: number): string {
  return numberFormat(locale, { style: 'currency', currency, minimumFractionDigits: digits, maximumFractionDigits: digits }).format(amount);
}

/**
 * An amount of money in the price's currency, as the locale writes it: the decimals the currency has
 * (two for the euro) from the smallest unit up, one more below it (`€0.004`, because five minutes
 * cost tenths of a cent), `€0.00` for nothing, and `< €0.001` for an amount too small even for
 * that, which would read as a zero.
 */
export function money(amount: number, currency: string, i18n: I18n): string {
  const base = currencyDigits(currency, i18n.locale);
  const digits = amount > 0 && amount < 10 ** -base ? base + 1 : base;
  try {
    if (amount > 0 && Number(amount.toFixed(digits)) === 0) {
      return `${LESS_THAN}${NBSP}${currencyText(10 ** -digits, currency, i18n.locale, digits)}`;
    }
    return currencyText(amount, currency, i18n.locale, digits);
  } catch {
    // A code Intl refuses is written as it is.
    return `${i18n.format.number(amount, digits)}${NBSP}${currency}`;
  }
}

/** The price of a kilowatt hour: the currency's own decimals, more when the price has them (`€0.285`), at most four. */
export function priceText(perKwh: number, currency: string, i18n: I18n): string {
  const base = currencyDigits(currency, i18n.locale);
  try {
    return numberFormat(i18n.locale, { style: 'currency', currency, minimumFractionDigits: base, maximumFractionDigits: Math.max(4, base) }).format(perKwh);
  } catch {
    return `${i18n.format.number(perKwh, 2)}${NBSP}${currency}`;
  }
}

/** The qualifiers of a rate that are not its basis: how much of it was measured, whether it is approximate, and whether it rests on few answers. */
export function rateQualifiers(rate: ElectricityRate, i18n: I18n): readonly string[] {
  const words: string[] = [];
  if (rate.measured_pct !== null) words.push(i18n.t('energy.rates.measured', { pct: i18n.format.percent(rate.measured_pct / 100) }));
  if (rate.approximate) words.push(i18n.t('energy.rates.approx'));
  if (rate.few) words.push(i18n.t('energy.rates.few'));
  return words;
}

/** The qualifier list of the Energy page's average: "GPU only" when the CPU was not in it, then the qualifiers. */
export function rateWords(rate: ElectricityRate, i18n: I18n): readonly string[] {
  return [...(rate.basis === 'gpu' ? [i18n.t('energy.rates.gpuOnly')] : []), ...rateQualifiers(rate, i18n)];
}
