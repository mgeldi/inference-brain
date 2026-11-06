import { createContext, useContext, useMemo } from 'react';
import type { ReactNode } from 'react';

import { createI18n, type I18n, type Language } from './index';

const fallback = createI18n('en');
const Context = createContext<I18n>(fallback);

/** Gives the components below it the translator of `language`. */
export function I18nProvider({ language, children }: { readonly language: Language; readonly children: ReactNode }) {
  const value = useMemo(() => createI18n(language), [language]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

/**
 * The translator of the nearest provider. Outside one it is English, so that the error screens
 * (which may render when the provider itself is what failed) always have words.
 */
export function useI18n(): I18n {
  return useContext(Context);
}
