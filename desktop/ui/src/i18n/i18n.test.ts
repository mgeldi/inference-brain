import { describe, expect, it } from 'vitest';

import { NBSP, PSEUDO_GROWTH, catalogOf, createFormat, createI18n, de, en, mapLeaves, pseudo, resolveLanguage } from './index';

/** Every leaf of a catalog as `dotted.path` to its text; a plural form is `path#one`, `path#other`. */
function leaves(tree: object, prefix = ''): Map<string, string> {
  const found = new Map<string, string>();
  for (const [key, value] of Object.entries(tree) as [string, string | object][]) {
    const path = prefix === '' ? key : `${prefix}.${key}`;
    if (typeof value === 'string') {
      found.set(path, value);
    } else if ('one' in value && 'other' in value && typeof value.one === 'string') {
      found.set(`${path}#one`, value.one);
      found.set(`${path}#other`, typeof value.other === 'string' ? value.other : '');
    } else {
      for (const [inner, text] of leaves(value, path)) found.set(inner, text);
    }
  }
  return found;
}

const placeholders = (text: string): string[] => [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1] ?? '').sort();

describe('i18n_de_satisfies_en_and_placeholders_match', () => {
  const english = leaves(en);
  const german = leaves(de);

  it('has the same keys in both catalogs', () => {
    expect([...german.keys()].sort()).toEqual([...english.keys()].sort());
  });

  it('has the same placeholders in every value', () => {
    const different = [...english].filter(([key, text]) => placeholders(text).join() !== placeholders(german.get(key) ?? '').join());

    expect(different.map(([key]) => key)).toEqual([]);
  });

  it('has no empty value', () => {
    const empty = [...english, ...german].filter(([, text]) => text.trim() === '');

    expect(empty).toEqual([]);
  });

  it('gives a plural both forms, and the count placeholder in at least the other form', () => {
    const plurals = [...english.keys()].filter((key) => key.endsWith('#other'));

    expect(plurals.length).toBeGreaterThan(0);
    for (const key of plurals) {
      expect(english.get(key.replace('#other', '#one'))).toBeDefined();
      expect(placeholders(english.get(key) ?? '')).toContain('count');
    }
  });
});

describe('pseudo_locale_expands_every_value', () => {
  it('makes every value of the catalog at least 40 % longer, with the placeholders intact', () => {
    const original = leaves(en);
    const expanded = leaves(catalogOf('xx'));

    for (const [key, text] of original) {
      const long = expanded.get(key) ?? '';
      expect(long.length, key).toBeGreaterThanOrEqual(Math.ceil(text.length * PSEUDO_GROWTH));
      expect(placeholders(long), key).toEqual(placeholders(text));
    }
  });

  it('accents the letters and brackets the whole value', () => {
    expect(pseudo('Open {name}')).toMatch(/^\[Öpéñ \{name\}( ~~~)+\]$/);
  });

  it('keeps the shape of the catalog', () => {
    const shape = mapLeaves({ a: { b: 'x', c: { one: 'y', other: 'z' } } }, (text) => text.toUpperCase());

    expect(shape).toEqual({ a: { b: 'X', c: { one: 'Y', other: 'Z' } } });
  });
});

describe('format_helpers', () => {
  const english = createFormat('en-US', en.unit);
  const german = createFormat('de-DE', de.unit);

  it('puts a no-break space before a unit and uses the decimal comma in German', () => {
    const gib = 1024 ** 3;

    expect(english.bytes(27.4 * gib)).toBe(`27.4${NBSP}GB`);
    expect(german.bytes(27.4 * gib)).toBe(`27,4${NBSP}GB`);
  });

  it('counts sizes at 1024 to the unit and leaves bytes and kilobytes whole', () => {
    expect(english.bytes(0)).toBe(`0${NBSP}B`);
    expect(english.bytes(1023)).toBe(`1,023${NBSP}B`);
    expect(english.bytes(1536)).toBe(`2${NBSP}KB`);
    expect(english.bytes(5 * 1024 ** 2)).toBe(`5.0${NBSP}MB`);
    expect(english.bytes(3 * 1024 ** 4)).toBe(`3.0${NBSP}TB`);
    expect(english.bytes(-5)).toBe(`0${NBSP}B`);
  });

  it('writes a duration with at most two parts', () => {
    const minute = 60_000;

    expect(english.duration(38_000)).toBe(`38${NBSP}s`);
    expect(english.duration(4 * minute + 12_000)).toBe(`4${NBSP}min 12${NBSP}s`);
    expect(english.duration(14 * minute + 12_000)).toBe(`14${NBSP}min`);
    expect(english.duration(134 * minute)).toBe(`2${NBSP}h 14${NBSP}min`);
    expect(english.duration(3 * 24 * 60 * minute + 4 * 60 * minute)).toBe(`3${NBSP}d 4${NBSP}h`);
    expect(english.duration(24 * 60 * minute + 60 * minute)).toBe(`1${NBSP}d 1${NBSP}h`);
    expect(german.duration(15 * 24 * 60 * minute + 60 * minute)).toBe(`15${NBSP}Tg. 1${NBSP}Std.`);
    expect(german.duration(24 * 60 * minute)).toBe(`1${NBSP}Tg.`);
    expect(german.duration(134 * minute)).toBe(`2${NBSP}Std. 14${NBSP}Min.`);
  });

  it('tells a step of a start under ten seconds to a tenth, as the row of an event does', () => {
    expect(german.durationExact(1900)).toBe(`1,9${NBSP}s`);
    expect(english.durationExact(1900)).toBe(`1.9${NBSP}s`);
    expect(english.durationExact(0)).toBe(`0.0${NBSP}s`);
    // Past ten seconds the parts of the plain duration say enough.
    expect(english.durationExact(12_773)).toBe(`12${NBSP}s`);
    expect(german.durationExact(65_400)).toBe(`1${NBSP}Min. 5${NBSP}s`);
  });

  it('writes how long ago something was in the unit that fits', () => {
    expect(english.ago(1000)).toBe('now');
    expect(english.ago(34_000)).toBe(`34${NBSP}s`);
    expect(english.ago(2 * 60_000)).toBe(`2${NBSP}min`);
    expect(english.ago(3 * 3_600_000)).toBe(`3${NBSP}h`);
    expect(german.ago(1000)).toBe('jetzt');
    expect(german.ago(4 * 86_400_000)).toBe(`4${NBSP}Tg.`);
  });

  it('formats a number, a percentage, a clock time and a list for the language', () => {
    expect(german.number(1234.5, 1)).toBe('1.234,5');
    expect(english.number(1234.5, 1)).toBe('1,234.5');
    expect(german.percent(0.5)).toBe(`50${NBSP}%`);
    expect(english.percent(0.5)).toBe('50%');
    expect(english.list(['a', 'b', 'c'])).toBe('a, b, and c');
    expect(german.list(['a', 'b', 'c'])).toBe('a, b und c');
    const afternoon = new Date(2026, 9, 30, 14, 31).getTime();
    expect(english.clock(afternoon)).toBe('14:31');
    expect(german.clock(afternoon)).toBe('14:31');
  });
});

describe('the translator', () => {
  it('fills placeholders and picks a plural form by the language', () => {
    const english = createI18n('en');
    const german = createI18n('de');

    expect(english.t('notice.modelReloaded', { model: 'Aster' })).toBe('Aster is loaded again');
    expect(english.tn('palette.results', 1)).toBe('1 result');
    expect(english.tn('palette.results', 1234)).toBe('1,234 results');
    expect(german.tn('palette.results', 1)).toBe('1 Ergebnis');
    expect(german.tn('palette.results', 2)).toBe('2 Ergebnisse');
    expect(german.t('nav.models')).toBe('Modelle');
  });

  it('speaks the pseudo-locale like English with longer words', () => {
    const pseudoLocale = createI18n('xx');

    expect(pseudoLocale.t('nav.models')).toMatch(/^\[Mödéls( ~~~)+\]$/);
    expect(pseudoLocale.locale).toBe('en-US');
  });

  it('turns a system language list and a preference into a language', () => {
    expect(resolveLanguage('auto', ['de-AT', 'en'])).toBe('de');
    expect(resolveLanguage('auto', ['de'])).toBe('de');
    expect(resolveLanguage('auto', ['en-GB'])).toBe('en');
    expect(resolveLanguage('auto', [])).toBe('en');
    expect(resolveLanguage('auto', ['dev'])).toBe('en');
    expect(resolveLanguage('en', ['de'])).toBe('en');
    expect(resolveLanguage('de', ['en'])).toBe('de');
  });

  it('asks for the values a message needs (checked by the compiler)', () => {
    const english = createI18n('en');
    // @ts-expect-error `model` is missing
    english.t('notice.modelReloaded');
    // @ts-expect-error a key that is not in the catalog
    english.t('nav.nothing');
    // @ts-expect-error a plural is not a plain message
    english.t('palette.results');
    // @ts-expect-error a plain message has no count
    english.tn('nav.home', 1);

    expect(english.t('nav.home')).toBe('Start');
  });
});
