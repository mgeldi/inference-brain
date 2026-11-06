import { describe, expect, it } from 'vitest';

import type { EnergyHistory } from '../../../api/energy';
import { createI18n } from '../../../i18n';
import { periodPrices } from '../prices';

const en = createI18n('en');
const de = createI18n('de');
const at = (month: number, day: number): number => new Date(2026, month - 1, day, 12).getTime();

function answer(patch: Partial<EnergyHistory>): EnergyHistory {
  return { from_ms: 0, to_ms: 1, step: '1d', now_ms: 1, sources: { cpu: 'hwmon', gpu: 'counter' }, currency: 'EUR', prices: [], totals: {} as EnergyHistory['totals'], buckets: [], owners: [], ...patch };
}

describe('the price a period was made at', () => {
  it('is the price of that time for a period in the past, never the price in force now', () => {
    const october = answer({ prices: [{ from_ms: 0, per_kwh: 0.3 }] });

    expect(periodPrices(october, en)).toBe('€0.30 per kWh');
    expect(periodPrices(october, de)).toBe('0,30 € je kWh');
  });

  it('names the date of a price that began inside the history', () => {
    const recent = answer({ prices: [{ from_ms: at(11, 6), per_kwh: 0.32 }] });

    expect(periodPrices(recent, en)).toBe('€0.32 per kWh since Nov 6, 2026');
  });

  it('lists every step of a period that holds a change: the first price, then each one with its date', () => {
    const november = answer({
      prices: [
        { from_ms: 0, per_kwh: 0.3 },
        { from_ms: at(11, 6), per_kwh: 0.32 },
        { from_ms: at(11, 12), per_kwh: 0.285 },
      ],
    });

    expect(periodPrices(november, en)).toBe('€0.30 per kWh, from Nov 6, 2026: €0.32, from Nov 12, 2026: €0.285');
    expect(periodPrices(november, de)).toBe('0,30 € je kWh, ab 6. Nov. 2026: 0,32 €, ab 12. Nov. 2026: 0,285 €');
  });

  it('is nothing without a price, or before the answer has come', () => {
    expect(periodPrices(answer({ currency: null, prices: [] }), en)).toBeNull();
    expect(periodPrices(answer({ prices: [] }), en)).toBeNull();
    expect(periodPrices(null, en)).toBeNull();
  });
});
