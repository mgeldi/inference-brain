// The API of this build. `createApi` is the only place that chooses between the two
// implementations, by `VITE_IB_API`, a constant the build replaces: in a production build the
// fixture branch, and the modules only it uses, are not in the bundle (the dist audit checks).
import type { IbApi } from './api';
import { createTauriApi } from './tauriApi';

export { CATALOG_REFUSALS, IbError, catalogRefusalOf } from './api';
export type { CatalogRefusal, IbApi, IbErrorKind } from './api';
export type * from './types';

export async function createApi(): Promise<IbApi> {
  if (import.meta.env.VITE_IB_API === 'fixture') {
    const { startFixturePage } = await import('./fixtureApi');
    return startFixturePage();
  }
  return createTauriApi();
}
