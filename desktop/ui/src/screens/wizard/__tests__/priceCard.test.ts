import { describe, expect, it } from 'vitest';

import { FIRST_CURRENCY, priceEdit, showsPriceCard } from '../priceCardModel';

// The electricity price the setup asks for (F17): when the card stands on the last step, and what a
// typed amount becomes. The price is the background service's, written by the action the Settings →
// Energy dialog sends, so the card asks for one thing the app already knows how to keep.

describe('when the setup asks for the electricity price', () => {
  it('asks while no price is set and the service can keep one', () => {
    expect(showsPriceCard({ supported: true, tariff: null, later: false })).toBe(true);
  });

  it('asks nowhere a price cannot be kept: an older service has no energy ledger', () => {
    expect(showsPriceCard({ supported: false, tariff: null, later: false })).toBe(false);
  });

  it('stops asking once a price is set, in any currency, at any amount', () => {
    expect(showsPriceCard({ supported: true, tariff: { per_kwh: 0.32, currency: 'EUR', since_ms: 0 }, later: false })).toBe(false);
    expect(showsPriceCard({ supported: true, tariff: { per_kwh: 0, currency: 'CHF', since_ms: 0 }, later: false })).toBe(false);
  });

  it('stops asking for the rest of the window when the person says "Later", and asks again in the next one', () => {
    expect(showsPriceCard({ supported: true, tariff: null, later: true })).toBe(false);
    // "Later" is the window's own, not a setting: a fresh window that finds no price asks again.
    expect(showsPriceCard({ supported: true, tariff: null, later: false })).toBe(true);
  });
});

describe('what the price field sends', () => {
  it('is the amount as the language writes it, the currency the energy screens use, and the whole history', () => {
    expect(priceEdit('0.32')).toEqual({ per_kwh: 0.32, currency: FIRST_CURRENCY, applies: 'whole_history' });
    expect(priceEdit('0,32')).toEqual({ per_kwh: 0.32, currency: FIRST_CURRENCY, applies: 'whole_history' });
    expect(priceEdit(' 1 ')).toEqual({ per_kwh: 1, currency: FIRST_CURRENCY, applies: 'whole_history' });
    expect(priceEdit('0.45', 'CHF')).toEqual({ per_kwh: 0.45, currency: 'CHF', applies: 'whole_history' });
  });

  it('is nothing at all for a text that is no price, so the field says what is missing and nothing is sent', () => {
    for (const text of ['', '   ', 'abc', '-1', '10.5', '1..2', '3 4', '.5', '1e3']) {
      expect(priceEdit(text), text).toBeNull();
    }
  });

  it('keeps the bounds of a price the daemon accepts: 0 is one, and 10 is the most', () => {
    expect(priceEdit('0')).toEqual({ per_kwh: 0, currency: FIRST_CURRENCY, applies: 'whole_history' });
    expect(priceEdit('10')).toEqual({ per_kwh: 10, currency: FIRST_CURRENCY, applies: 'whole_history' });
  });
});
