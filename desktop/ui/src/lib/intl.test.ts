import { afterEach, describe, expect, it, vi } from 'vitest';

import { collator, dateTimeFormat, listFormat, numberFormat, pluralRules, relativeTimeFormat } from './intl';

const LOCALES = ['de-DE', 'en-US'] as const;

describe('a formatter is built once per locale and options', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('answers the same object for the same arguments, and another for other options or another locale', () => {
    const first = numberFormat('de-DE', { minimumFractionDigits: 1, maximumFractionDigits: 1 });

    expect(numberFormat('de-DE', { minimumFractionDigits: 1, maximumFractionDigits: 1 })).toBe(first);
    expect(numberFormat('de-DE', { minimumFractionDigits: 2, maximumFractionDigits: 2 })).not.toBe(first);
    expect(numberFormat('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 1 })).not.toBe(first);
    expect(numberFormat('de-DE')).toBe(numberFormat('de-DE', undefined));
    expect(numberFormat('de-DE')).not.toBe(first);
  });

  it('keeps one object per kind, not one across kinds', () => {
    const options = { day: 'numeric', month: 'short' } as const;

    expect(dateTimeFormat('en-US', options)).toBeInstanceOf(Intl.DateTimeFormat);
    expect(listFormat('en-US', { style: 'long', type: 'conjunction' })).toBeInstanceOf(Intl.ListFormat);
    expect(pluralRules('en-US')).toBeInstanceOf(Intl.PluralRules);
    expect(relativeTimeFormat('en-US', { numeric: 'auto' })).toBeInstanceOf(Intl.RelativeTimeFormat);
    expect(collator('en-US', { numeric: true })).toBeInstanceOf(Intl.Collator);
    expect(dateTimeFormat('en-US', options)).toBe(dateTimeFormat('en-US', options));
    expect(collator('en-US', { numeric: true })).toBe(collator('en-US', { numeric: true }));
  });

  it('follows a switch of language: each locale reads its own formatter, back and forth, and keeps them', () => {
    const german = numberFormat('de-DE', { style: 'percent' });
    const english = numberFormat('en-US', { style: 'percent' });

    expect(german.resolvedOptions().locale).toBe('de-DE');
    expect(english.resolvedOptions().locale).toBe('en-US');
    for (let round = 0; round < 3; round += 1) {
      expect(numberFormat('de-DE', { style: 'percent' })).toBe(german);
      expect(numberFormat('en-US', { style: 'percent' })).toBe(english);
    }
    expect(german.format(0.5)).toBe(new Intl.NumberFormat('de-DE', { style: 'percent' }).format(0.5));
    expect(english.format(0.5)).toBe(new Intl.NumberFormat('en-US', { style: 'percent' }).format(0.5));
  });

  it('keeps nothing of a constructor that refuses its options, and refuses again', () => {
    expect(() => numberFormat('en-US', { style: 'currency', currency: 'NOT-A-CODE' })).toThrow(RangeError);
    expect(() => numberFormat('en-US', { style: 'currency', currency: 'NOT-A-CODE' })).toThrow(RangeError);
    expect(numberFormat('en-US', { style: 'currency', currency: 'EUR' }).format(1)).toBe('€1.00');
  });

  it('follows the machine into another time zone: a date formatter is kept per offset from UTC', () => {
    const options = { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } as const;
    const here = dateTimeFormat('en-US', options);

    const offset = vi.spyOn(Date.prototype, 'getTimezoneOffset');
    offset.mockReturnValue(new Date().getTimezoneOffset() + 60);
    const travelled = dateTimeFormat('en-US', options);
    expect(travelled).not.toBe(here);
    expect(dateTimeFormat('en-US', options)).toBe(travelled);

    offset.mockRestore();
    expect(dateTimeFormat('en-US', options)).toBe(here);
  });

  it('keeps at most MAX_KEPT of a kind and then starts over, so an open set of options cannot grow it', async () => {
    vi.resetModules();
    const fresh = await import('./intl');
    const distinct = (index: number): Intl.NumberFormatOptions => ({ minimumIntegerDigits: (index % 21) + 1, maximumSignificantDigits: Math.floor(index / 21) + 1 });
    const first = fresh.numberFormat('en-US', distinct(0));
    for (let index = 1; index < fresh.MAX_KEPT; index += 1) fresh.numberFormat('en-US', distinct(index));

    expect(fresh.numberFormat('en-US', distinct(0))).toBe(first);
    expect(fresh.numberFormat('en-US', distinct(fresh.MAX_KEPT)).format(1)).toBe(new Intl.NumberFormat('en-US', distinct(fresh.MAX_KEPT)).format(1));
    expect(fresh.numberFormat('en-US', distinct(0))).not.toBe(first);
    expect(fresh.numberFormat('en-US', distinct(0)).format(1234)).toBe(first.format(1234));
  });
});

describe('a kept formatter writes what a new one writes', () => {
  const numbers = [0, 1, -1, 0.05, 0.5, 1.5, 27.4, 999.995, 1234.5678, 12_345_678.9, -0.004, 1e12, Number.NaN, Number.POSITIVE_INFINITY];
  const numberOptions: Intl.NumberFormatOptions[] = [
    {},
    { minimumFractionDigits: 0, maximumFractionDigits: 0 },
    { minimumFractionDigits: 1, maximumFractionDigits: 1 },
    { minimumFractionDigits: 3, maximumFractionDigits: 3 },
    { style: 'percent', maximumFractionDigits: 0 },
    { useGrouping: false, maximumFractionDigits: 4 },
    { notation: 'compact', maximumFractionDigits: 1 },
    { style: 'currency', currency: 'EUR' },
    { style: 'currency', currency: 'USD', minimumFractionDigits: 3, maximumFractionDigits: 4 },
    { style: 'currency', currency: 'JPY' },
    { style: 'currency', currency: 'KWD', minimumFractionDigits: 3, maximumFractionDigits: 3 },
  ];
  const instants = [0, 1_700_000_000_000, 1_762_300_800_000, 1_783_000_000_000, Date.UTC(2026, 2, 29, 0, 59, 59), Date.UTC(2026, 9, 25, 0, 30, 0)];
  const dateOptions: Intl.DateTimeFormatOptions[] = [
    {},
    { dateStyle: 'medium' },
    { day: 'numeric', month: 'short' },
    { day: 'numeric', month: 'short', year: 'numeric' },
    { weekday: 'short', day: 'numeric', month: 'short', year: 'numeric' },
    { month: 'long', year: 'numeric' },
    { month: 'short', year: 'numeric' },
    { year: 'numeric' },
    { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' },
    { hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' },
    { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' },
  ];

  it('for numbers, in both languages, switching between them', () => {
    for (const value of numbers) {
      for (const options of numberOptions) {
        for (const locale of [...LOCALES, ...[...LOCALES].reverse()]) {
          expect(numberFormat(locale, options).format(value), `${locale} ${JSON.stringify(options)} ${String(value)}`).toBe(new Intl.NumberFormat(locale, options).format(value));
        }
      }
    }
  });

  it('for dates and times, in both languages, switching between them', () => {
    for (const instant of instants) {
      for (const options of dateOptions) {
        for (const locale of [...LOCALES, ...[...LOCALES].reverse()]) {
          expect(dateTimeFormat(locale, options).format(instant), `${locale} ${JSON.stringify(options)} ${String(instant)}`).toBe(new Intl.DateTimeFormat(locale, options).format(instant));
        }
      }
    }
  });

  it('for lists, plural categories, relative times and the order of names', () => {
    const lists = [[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['voice-agent', 'chat', 'coder', 'notes']];
    for (const locale of LOCALES) {
      for (const items of lists) {
        const options = { style: 'long', type: 'conjunction' } as const;
        expect(listFormat(locale, options).format(items)).toBe(new Intl.ListFormat(locale, options).format(items));
      }
      for (const count of [0, 1, 2, 5, 11, 21, 100, 1.5]) {
        expect(pluralRules(locale).select(count)).toBe(new Intl.PluralRules(locale).select(count));
      }
      for (const value of [-3, -1, 0, 1, 2]) {
        expect(relativeTimeFormat(locale, { numeric: 'auto' }).format(value, 'day')).toBe(new Intl.RelativeTimeFormat(locale, { numeric: 'auto' }).format(value, 'day'));
      }
      const names = ['Qwen3 30B', 'qwen3 4B', 'Aster 35B-A3B', 'aster 9B', 'Ärger 2', 'Zebra 10', 'Zebra 9'];
      const options = { numeric: true, sensitivity: 'base' } as const;
      expect([...names].sort(collator(locale, options).compare)).toEqual([...names].sort(new Intl.Collator(locale, options).compare));
    }
  });
});
