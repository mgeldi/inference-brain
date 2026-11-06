// Where the recipe of a model is shown (the recipe block). It is a place and nothing else: empty it
// takes no room, and what fills it is passed as children. It sits under the model's settings in
// both views, so a Simple page and an Expert page have the recipe in the same place.
import type { ReactNode } from 'react';

export const PROVENANCE_ID = 'md-provenance';

export function ProvenanceSlot({ children }: { readonly children?: ReactNode }) {
  return (
    <div id={PROVENANCE_ID} data-slot="provenance" className="empty:hidden">
      {children}
    </div>
  );
}
