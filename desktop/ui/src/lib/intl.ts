// The one place an `Intl` formatter is built. Building one (`new Intl.NumberFormat`) costs 10-25 us,
// against well under 1 us to format with one that is kept, and a screen formats dozens to hundreds
// of figures on every dashboard tick. Each function here answers the same object for the same locale
// and the same options, so a formatter is built once and then only used. A new `Intl.*` outside this
// file is refused by the lint (`no-restricted-syntax`).
//
// The locale tag is part of the key, so a language switch asks for another formatter and never
// reads a stale one: nothing needs invalidating, and the entries of the language that was left stay
// (there are two locales, so they stay few). A formatter whose options are not a closed set (a
// currency code a person typed) cannot grow the cache without bound: past `MAX_KEPT` entries of one
// kind the kind starts over.

/** The most formatters of one kind that are kept. The app has about forty distinct ones. */
export const MAX_KEPT = 256;

type Maker<T, O extends object> = (locale: string, options?: O) => T;

/**
 * A function that answers the formatter of a locale and options, building it on first use.
 * `zoned` adds the clock's current offset from UTC to the key: a date formatter reads the machine's
 * time zone when it is built, and a window that stays open while the machine moves to another zone
 * (or the clocks change) must follow it as a formatter built per call did.
 */
function keeper<T extends object, O extends object>(make: Maker<T, O>, zoned = false): Maker<T, O> {
  const kept = new Map<string, T>();
  return (locale, options) => {
    const zone = zoned ? String(new Date().getTimezoneOffset()) : '';
    const key = `${locale}|${zone}|${options === undefined ? '' : JSON.stringify(options)}`;
    let found = kept.get(key);
    if (found === undefined) {
      // A constructor that refuses its options (an unknown currency code) throws here and keeps nothing.
      found = make(locale, options);
      if (kept.size >= MAX_KEPT) kept.clear();
      kept.set(key, found);
    }
    return found;
  };
}

/** `new Intl.NumberFormat(locale, options)`, kept. */
export const numberFormat = keeper((locale, options?: Intl.NumberFormatOptions) => new Intl.NumberFormat(locale, options));

/** `new Intl.DateTimeFormat(locale, options)`, kept for the machine's current time zone. */
export const dateTimeFormat = keeper((locale, options?: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(locale, options), true);

/** `new Intl.ListFormat(locale, options)`, kept. */
export const listFormat = keeper((locale, options?: Intl.ListFormatOptions) => new Intl.ListFormat(locale, options));

/** `new Intl.PluralRules(locale, options)`, kept. */
export const pluralRules = keeper((locale, options?: Intl.PluralRulesOptions) => new Intl.PluralRules(locale, options));

/** `new Intl.RelativeTimeFormat(locale, options)`, kept. */
export const relativeTimeFormat = keeper((locale, options?: Intl.RelativeTimeFormatOptions) => new Intl.RelativeTimeFormat(locale, options));

/** `new Intl.Collator(locale, options)`, kept: the dearest of them all to build (it loads the locale's collation rules). */
export const collator = keeper((locale, options?: Intl.CollatorOptions) => new Intl.Collator(locale, options));
