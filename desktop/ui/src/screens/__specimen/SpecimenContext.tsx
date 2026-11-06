import { createContext, useContext } from 'react';

import type { SpecimenCopy } from './copy';

/** The catalog of the language the page was asked for. */
export const CopyContext = createContext<SpecimenCopy | null>(null);

export function useCopy(): SpecimenCopy {
  const copy = useContext(CopyContext);
  if (copy === null) throw new Error('useCopy() was called outside the specimen page');
  return copy;
}

/** Formats a number for the page's language (the German decimal comma shows in the data). */
export const NumberContext = createContext<(value: number, digits?: number) => string>((value) => String(value));

export function useNumber(): (value: number, digits?: number) => string {
  return useContext(NumberContext);
}
