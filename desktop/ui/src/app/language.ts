// Which language the window speaks: the preference, resolved against the system's languages; and
// the pseudo-locale of the overflow checks, which only the fixture build and `vite dev` can ask for.
import type { LanguagePreference, Language } from '../i18n';
import { resolveLanguage } from '../i18n';

/** `?lang=xx` in the address, where a build allows it. */
export function pseudoRequested(search: string, allowed: boolean): boolean {
  return allowed && new URLSearchParams(search).get('lang') === 'xx';
}

/** The page's language for a saved preference. */
export function languageFor(preference: LanguagePreference, systemLanguages: readonly string[], pseudo: boolean): Language {
  return pseudo ? 'xx' : resolveLanguage(preference, systemLanguages);
}

/** Whether this build lets the address ask for the pseudo-locale (a constant the build replaces). */
export const PSEUDO_ALLOWED: boolean = import.meta.env.DEV || import.meta.env.VITE_IB_API === 'fixture';
