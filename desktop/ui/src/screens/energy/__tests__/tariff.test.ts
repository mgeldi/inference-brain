import { describe, expect, it } from 'vitest';

import type { EnergyState } from '../../../api/energy';
import { clearTariff, priceSince, setTariff } from '../tariff';

function state(patch: Partial<EnergyState> = {}): EnergyState {
  return {
    tariff: { per_kwh: 0.32, currency: 'EUR', since_ms: 1_000 },
    sources: { cpu: 'hwmon', gpu: 'counter' },
    persistence: { status: 'writable', error: null },
    recorded_since_ms: 500,
    ...patch,
  };
}

describe('the control actions of the electricity price', () => {
  it('sends the price with the tag beside its fields, as the library reads it', () => {
    expect(setTariff({ per_kwh: 0.32, currency: 'EUR', applies: 'from_now' })).toEqual({
      action: 'control',
      command: { action: 'set_tariff', per_kwh: 0.32, currency: 'EUR', applies: 'from_now' },
    });
    expect(JSON.stringify(setTariff({ per_kwh: 0.3, currency: 'CHF', applies: 'whole_history' }))).toBe(
      '{"action":"control","command":{"action":"set_tariff","per_kwh":0.3,"currency":"CHF","applies":"whole_history"}}',
    );
  });

  it('removes every price with a command that carries nothing', () => {
    expect(clearTariff()).toEqual({ action: 'control', command: { action: 'clear_tariff' } });
  });
});

describe('from when the price shown holds', () => {
  it('is the step of the price when it has a date', () => {
    expect(priceSince(state())).toBe(1_000);
  });

  it('is the start of the history for the first price, which holds for all of it', () => {
    expect(priceSince(state({ tariff: { per_kwh: 0.32, currency: 'EUR', since_ms: 0 } }))).toBe(500);
    expect(priceSince(state({ tariff: { per_kwh: 0.32, currency: 'EUR', since_ms: 0 }, recorded_since_ms: null }))).toBeNull();
  });

  it('is unknown without a price or without a ledger', () => {
    expect(priceSince(state({ tariff: null }))).toBeNull();
    expect(priceSince(null)).toBeNull();
  });
});
