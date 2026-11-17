// The electricity price as a person types it: a number with a comma or a point, in the language's
// own way, and the currencies the dialog offers. Pure.
import { numberFormat } from '../../lib/intl';

/** The currencies of the picker (ISO 4217); the price's own is added when it is another. */
export const CURRENCIES: readonly string[] = ['EUR', 'USD', 'GBP', 'CHF', 'SEK', 'NOK', 'DKK', 'PLN', 'CZK'];

/** The most a kilowatt hour can cost for a field to accept it: a typo, not a price, above this. */
export const MAX_PRICE = 10;

/**
 * The amount of a field, or `null` when it is not a price: empty, not a number, negative or absurd.
 * A comma or a point is the decimal separator; a thousands separator has no place in a price.
 */
export function parseAmount(text: string): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (!/^\d+(\.\d+)?$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return Number.isFinite(value) && value <= MAX_PRICE ? value : null;
}

/** The amount as the field shows it: the language's decimal separator, no grouping, up to four digits. */
export function formatAmount(amount: number, locale: string): string {
  return numberFormat(locale, { useGrouping: false, maximumFractionDigits: 4 }).format(amount);
}
