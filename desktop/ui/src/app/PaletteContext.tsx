import { createContext, useContext } from 'react';

/** How anything in the shell opens the palette; the element that asked gets the focus back. */
export interface PaletteControl {
  open(opener?: HTMLElement | null): void;
}

export const PaletteContext = createContext<PaletteControl | null>(null);

export function usePalette(): PaletteControl {
  const control = useContext(PaletteContext);
  if (control === null) throw new Error('the palette control is missing: render inside <Shell>');
  return control;
}
