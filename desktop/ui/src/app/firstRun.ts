// The first launch: when nothing is set up yet and the setup was never finished or put off, the
// window opens on the wizard instead of an empty Start. Decided once per run, from the address
// the window was opened at (a deep link or a reload on a screen stays where it is), and never when
// the daemon cannot be asked: not hearing from it says nothing about whether things are set up.
// The one exception is a setup that is pending (`setupPending`: no catalog file, or a catalog with no
// model): that is known without the daemon, and on a first run no daemon runs until the first model,
// so `gone` does not hold it back.
import type { ProductSnapshot, UiPrefs } from '../api';
import { setupPending } from './liveState';
import type { Connection } from './store';

/** Nothing to run: no catalog file, or an unconfigured catalog without a single model. */
export function needsSetup(product: ProductSnapshot, modelCount: number): boolean {
  if (product.catalog_state.state === 'missing') return true;
  return !product.catalog.configured && modelCount === 0;
}

export interface FirstRunInput {
  /** The window was opened at the bare address, with no screen in it (the app's own launch). */
  readonly launchedAtRoot: boolean;
  readonly pathname: string;
  readonly prefs: UiPrefs | null;
  readonly product: ProductSnapshot | null;
  readonly modelCount: number;
  readonly connection: Connection;
}

/** Where the first launch goes: the wizard, or nowhere (`null`: stay). */
export function firstRunTarget(input: FirstRunInput): '/wizard' | null {
  const { prefs, product, connection } = input;
  if (!input.launchedAtRoot || input.pathname !== '/') return null;
  if (prefs === null || product === null) return null;
  if (connection === 'unknown') return null;
  if (connection === 'gone' && !setupPending(product)) return null;
  if (prefs.wizard_done) return null;
  return needsSetup(product, input.modelCount) ? '/wizard' : null;
}

/** True once there is enough to decide: preferences, the product and a connection word are in. */
export function canDecide(input: Pick<FirstRunInput, 'prefs' | 'product' | 'connection'>): boolean {
  return input.prefs !== null && input.product !== null && input.connection !== 'unknown';
}
