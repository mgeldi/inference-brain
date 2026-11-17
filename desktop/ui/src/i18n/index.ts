// The typed catalogs and the one place that turns a key into words. No i18n library: a catalog is
// an object, a key is its dotted path, and the compiler knows both. `de` has to have the keys of
// `en`; the placeholders of a key are read from its English text, so `t('notice.modelReloaded')`
// without `{ model }` does not compile.
import { de } from './de';
import { en, type Catalog } from './en';
import { pluralRules } from '../lib/intl';
import { createFormat, intlLocale, type Format } from './format';
import { mapLeaves, pseudo } from './pseudo';

export { en, de };
export type { Catalog };
export { NBSP, createFormat, intlLocale } from './format';
export type { Format, FormatUnits } from './format';
export { PSEUDO_GROWTH, mapLeaves, pseudo } from './pseudo';

/** `xx` is the pseudo-locale of the overflow checks; it is never a saved preference. */
export type Language = 'en' | 'de' | 'xx';
/** What the preference file may say. */
export type LanguagePreference = 'auto' | 'en' | 'de';

interface Plural {
  readonly one: string;
  readonly other: string;
}
type English = typeof en;

type PathsOf<T, Prefix extends string = ''> = {
  readonly [K in keyof T & string]: T[K] extends string
    ? `${Prefix}${K}`
    : T[K] extends Plural
      ? `${Prefix}${K}`
      : PathsOf<T[K], `${Prefix}${K}.`>;
}[keyof T & string];
type Leaf<T, Path extends string> = Path extends `${infer Head}.${infer Rest}`
  ? Head extends keyof T
    ? Leaf<T[Head], Rest>
    : never
  : Path extends keyof T
    ? T[Path]
    : never;

/** The keys whose value is a plain string, and the keys whose value is a plural. */
export type MessageKey = { [P in PathsOf<English>]: Leaf<English, P> extends string ? P : never }[PathsOf<English>];
export type PluralKey = { [P in PathsOf<English>]: Leaf<English, P> extends Plural ? P : never }[PathsOf<English>];

type Names<S extends string> = S extends `${string}{${infer Name}}${infer Rest}` ? Name | Names<Rest> : never;
type Text<K extends MessageKey> = Leaf<English, K> & string;
type PluralText<K extends PluralKey> = Leaf<English, K> extends Plural ? Leaf<English, K>['one'] | Leaf<English, K>['other'] : never;

/** The values a message takes: one per `{placeholder}` of its English text. */
export type Values<Name extends string> = Readonly<Record<Name, string | number>>;
/**
 * The values the messages `K` (a union of keys) take together: one per placeholder of any of their
 * English texts. A caller that holds keys as data (a toast) types its values with this, so that a
 * placeholder it does not fill is a compile error, not a `{words}` on the screen.
 */
export type MessageValues<K extends MessageKey> = Values<Names<Text<K>>>;
type MessageArgs<K extends MessageKey> = [Names<Text<K>>] extends [never] ? [] : [values: Values<Names<Text<K>>>];
type PluralArgs<K extends PluralKey> = [Exclude<Names<PluralText<K>>, 'count'>] extends [never]
  ? []
  : [values: Values<Exclude<Names<PluralText<K>>, 'count'>>];

export interface I18n {
  readonly language: Language;
  /** The `Intl` locale tag. */
  readonly locale: string;
  readonly t: <K extends MessageKey>(key: K, ...values: MessageArgs<K>) => string;
  /**
   * A message whose key and values are data (a toast the store described): the placeholders are
   * not checked by the compiler here, so a caller that knows its key uses `t`.
   */
  readonly dynamic: (key: MessageKey, values?: Readonly<Record<string, string | number>>) => string;
  /**
   * The names of the placeholders of `key` that `values` does not fill. A message with any left
   * would show `{name}` as it stands, which no one is meant to read.
   */
  readonly unfilled: (key: MessageKey, values?: Readonly<Record<string, string | number>>) => readonly string[];
  /**
   * `dynamic`, or `null` when a placeholder is left unfilled or the words come out blank: the
   * caller drops what it could not say instead of showing a raw `{name}` or an empty line.
   */
  readonly said: (key: MessageKey, values?: Readonly<Record<string, string | number>>) => string | null;
  /** A plural message: `{count}` is filled with the number formatted for the language. */
  readonly tn: <K extends PluralKey>(key: K, count: number, ...values: PluralArgs<K>) => string;
  readonly format: Format;
}

function lookup(catalog: unknown, key: string): unknown {
  let node: unknown = catalog;
  for (const part of key.split('.')) {
    if (typeof node !== 'object' || node === null) return undefined;
    node = (node as Record<string, unknown>)[part];
  }
  return node;
}

/** The placeholders of `text` that `values` has no entry for. */
function unfilledIn(text: string, values: Readonly<Record<string, string | number>>): readonly string[] {
  const names = [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1] ?? '');
  return [...new Set(names)].filter((name) => values[name] === undefined);
}

function fill(text: string, values: Readonly<Record<string, string | number>>): string {
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => {
    const value = values[name];
    return value === undefined ? whole : String(value);
  });
}

/** The catalog of a language: the pseudo-locale is the English one run through `pseudo`. */
export function catalogOf(language: Language): Catalog {
  if (language === 'de') return de;
  if (language === 'xx') return mapLeaves(en as Catalog, pseudo);
  return en;
}

/** The translator of a language. */
export function createI18n(language: Language): I18n {
  const catalog = catalogOf(language);
  const locale = intlLocale(language);
  const format = createFormat(locale, catalog.unit);
  const plurals = pluralRules(locale);
  const read = (key: string): unknown => lookup(catalog, key);
  return {
    language,
    locale,
    format,
    t: (key: string, values: Readonly<Record<string, string | number>> = {}) => {
      const text = read(key);
      return typeof text === 'string' ? fill(text, values) : key;
    },
    dynamic: (key, values = {}) => {
      const text = read(key);
      return typeof text === 'string' ? fill(text, values) : key;
    },
    unfilled: (key, values = {}) => {
      const text = read(key);
      return typeof text === 'string' ? unfilledIn(text, values) : [];
    },
    said: (key, values = {}) => {
      const text = read(key);
      if (typeof text !== 'string' || unfilledIn(text, values).length > 0) return null;
      const words = fill(text, values);
      return words.trim() === '' ? null : words;
    },
    tn: (key: string, count: number, values: Readonly<Record<string, string | number>> = {}) => {
      const forms = read(key) as Plural | undefined;
      if (forms === undefined || typeof forms === 'string') return key;
      const form = plurals.select(count) === 'one' ? forms.one : forms.other;
      return fill(form, { ...values, count: format.number(count) });
    },
  };
}

/** The UI language a preference and the system's languages come to. */
export function resolveLanguage(preference: LanguagePreference, systemLanguages: readonly string[]): 'en' | 'de' {
  if (preference !== 'auto') return preference;
  const first = systemLanguages[0]?.toLowerCase() ?? 'en';
  return first === 'de' || first.startsWith('de-') ? 'de' : 'en';
}
