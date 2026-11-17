import { afterEach, describe, expect, it, vi } from 'vitest';

import { createFormat, createI18n, de, en, intlLocale, type Format, type FormatUnits } from './index';

// `createFormat` built an `Intl` object for every figure it wrote. It keeps them now (`lib/intl.ts`).
// This is the old implementation as it was, word for word, and the table of values both are run over:
// the strings must be the same, in both languages, in any order of asking.

const NBSP = '\u00a0';
const SECOND = 1000;
const TEN_SECOND = 10 * SECOND;
const MINUTE = 60 * SECOND;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const KIB = 1024;
function legacyFormat(locale: string, units: FormatUnits): Format {
  const withUnit = (value: string, unit: string): string => `${value}${NBSP}${unit}`;
  const number = (value: number, digits = 0): string =>
    new Intl.NumberFormat(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value);
  const whole = (value: number): string => number(Math.floor(value));
  const part = (value: number, unit: string): string => withUnit(whole(value), unit);
  const dayPart = (value: number): string => part(value, units.day);
  const bytes = (count: number): string => {
    const steps = [units.byte, units.kilobyte, units.megabyte, units.gigabyte, units.terabyte];
    let value = Math.max(0, count);
    let step = 0;
    while (value >= KIB && step < steps.length - 1) {
      value /= KIB;
      step += 1;
    }
    return withUnit(number(value, step <= 1 ? 0 : 1), steps[step] ?? units.byte);
  };
  const duration = (milliseconds: number): string => {
    const ms = Math.max(0, milliseconds);
    if (ms < MINUTE) return part(ms / SECOND, units.second);
    if (ms < HOUR) {
      const minutes = Math.floor(ms / MINUTE);
      const seconds = Math.floor((ms % MINUTE) / SECOND);
      return minutes < 10 && seconds > 0 ? `${part(minutes, units.minute)} ${part(seconds, units.second)}` : part(minutes, units.minute);
    }
    if (ms < DAY) {
      const hours = Math.floor(ms / HOUR);
      const minutes = Math.floor((ms % HOUR) / MINUTE);
      return minutes > 0 ? `${part(hours, units.hour)} ${part(minutes, units.minute)}` : part(hours, units.hour);
    }
    const days = Math.floor(ms / DAY);
    const hours = Math.floor((ms % DAY) / HOUR);
    return hours > 0 ? `${dayPart(days)} ${part(hours, units.hour)}` : dayPart(days);
  };
  const durationExact = (milliseconds: number): string => {
    const ms = Math.max(0, milliseconds);
    return ms < TEN_SECOND ? withUnit(number(ms / SECOND, 1), units.second) : duration(ms);
  };
  const ago = (milliseconds: number): string => {
    const ms = Math.max(0, milliseconds);
    if (ms < 5 * SECOND) return units.now;
    if (ms < MINUTE) return part(ms / SECOND, units.second);
    if (ms < HOUR) return part(ms / MINUTE, units.minute);
    if (ms < DAY) return part(ms / HOUR, units.hour);
    return part(ms / DAY, units.day);
  };
  return {
    number,
    rate: (value) => number(value, Number.isInteger(value) ? 0 : 1),
    percent: (fraction) => new Intl.NumberFormat(locale, { style: 'percent', maximumFractionDigits: 0 }).format(fraction),
    bytes,
    duration,
    durationExact,
    ago,
    clock: (epochMs) => new Intl.DateTimeFormat(locale, { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(epochMs),
    list: (items) => new Intl.ListFormat(locale, { style: 'long', type: 'conjunction' }).format(items),
  };
}

const VALUES = [0, 0.04, 0.5, 0.96, 1, 1.5, 5, 9.99, 10, 27.4, 61.25, 100, 999.5, 1234.567, 65_536, 1e6, -2, 1e12];
const BYTES = [-5, 0, 1, 1023, 1024, 1536, 1024 ** 2 - 1, 5.5 * 1024 ** 2, 27.4 * 1024 ** 3, 1024 ** 4, 3.2 * 1024 ** 4, 5000 * 1024 ** 4];
const SPANS = [
  -1, 0, 1, 999, 1000, 1900, 4999, 5000, 9999, 10_000, 59_999, 60_000, 61_000, 599_000, 600_000, 3_599_000, 3_600_000, 3_660_000, 8_040_000, 86_399_000, 86_400_000, 90_000_000,
  97_200_000, 345_600_000,
];
const INSTANTS = [0, 1_700_000_000_000, 1_762_300_800_000, Date.UTC(2026, 2, 29, 0, 59, 59), Date.UTC(2026, 9, 25, 23, 5, 0), 1_783_000_000_000];
const LISTS = [[], ['a'], ['a', 'b'], ['a', 'b', 'c'], ['voice-agent', 'chat', 'coder', 'notes']];

/** Every function of a `Format` over the table, as one string per call, for one language. */
function everything(format: Format): string[] {
  return [
    ...VALUES.flatMap((value) => [format.number(value), format.number(value, 1), format.number(value, 3), format.rate(value), format.percent(value)]),
    ...BYTES.map((count) => format.bytes(count)),
    ...SPANS.flatMap((span) => [format.duration(span), format.durationExact(span), format.ago(span)]),
    ...INSTANTS.map((instant) => format.clock(instant)),
    ...LISTS.map((items) => format.list(items)),
  ];
}

const unitsOf = (language: 'en' | 'de'): FormatUnits => (language === 'de' ? de.unit : en.unit);

describe('the format helpers say what they said before the formatters were kept', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.resetModules();
  });

  it('writes every figure of the table the same, in English and in German', () => {
    for (const language of ['en', 'de'] as const) {
      const locale = intlLocale(language);
      const old = everything(legacyFormat(locale, unitsOf(language)));
      const now = everything(createFormat(locale, unitsOf(language)));

      expect(now.length).toBeGreaterThan(150);
      expect(now).toEqual(old);
    }
  });

  it('writes them the same when the language switches back and forth between calls', () => {
    const english = createFormat(intlLocale('en'), en.unit);
    const german = createFormat(intlLocale('de'), de.unit);
    const oldEnglish = legacyFormat(intlLocale('en'), en.unit);
    const oldGerman = legacyFormat(intlLocale('de'), de.unit);

    for (const value of VALUES) {
      for (const [now, old] of [[english, oldEnglish], [german, oldGerman], [english, oldEnglish], [german, oldGerman]] as const) {
        expect(now.number(value, 1)).toBe(old.number(value, 1));
        expect(now.percent(value)).toBe(old.percent(value));
        expect(now.bytes(value * KIB)).toBe(old.bytes(value * KIB));
      }
    }
    expect(english.number(1234.5, 1)).toBe('1,234.5');
    expect(german.number(1234.5, 1)).toBe('1.234,5');
  });

  it('writes the same through a translator built after the language was switched', () => {
    const first = createI18n('de');
    const second = createI18n('en');
    const third = createI18n('de');

    expect(first.format.number(27.4, 1)).toBe('27,4');
    expect(second.format.number(27.4, 1)).toBe('27.4');
    expect(third.format.bytes(28 * 1024 ** 3)).toBe(first.format.bytes(28 * 1024 ** 3));
    expect(first.tn('models.results', 1)).toBe(third.tn('models.results', 1));
    expect(createI18n('xx').format.number(27.4, 1)).toBe('27.4');
  });

  it('builds one Intl.NumberFormat per digit count however many figures it writes', async () => {
    const Original = Intl.NumberFormat;
    let built = 0;
    class Counting extends Original {
      constructor(...args: ConstructorParameters<typeof Original>) {
        super(...args);
        built += 1;
      }
    }
    Reflect.set(Intl, 'NumberFormat', Counting);
    try {
      vi.resetModules();
      const fresh = await import('./format');
      const format = fresh.createFormat('de-DE', de.unit);
      for (let index = 0; index < 1000; index += 1) {
        format.number(index * 1.37, 0);
        format.number(index * 1.37, 1);
        format.bytes(index * 4096 + 1);
        format.percent(index / 1000);
        format.rate(index);
      }
    } finally {
      Reflect.set(Intl, 'NumberFormat', Original);
    }

    // digits 0, digits 1 and the percent formatter: three, however often they are asked for
    expect(built).toBe(3);
  });
});
