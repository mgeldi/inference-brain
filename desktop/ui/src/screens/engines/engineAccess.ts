// Whether an engine can be used on this PC, for every place that offers models or engines: it is
// installed, it can be installed, or it cannot run here and why. Two sources answer together. The
// support row knows the card's architecture and driver (Basalt's check), the ranking's route knows
// the system and the maker of the card. Neither alone is enough: an older NVIDIA card has an
// `automatic` route for Basalt, and a PC without an NVIDIA card an `unknown` support verdict.
import type { ProductSnapshot, Route } from '../../api';
import type { I18n } from '../../i18n';
import { becauseWords } from '../wizard/engineWords';
import { FAMILIES } from './model';

export type EngineAccess =
  | { readonly state: 'installed' }
  | { readonly state: 'installable' }
  | { readonly state: 'blocked'; readonly reason: 'gpu' | 'driver' }
  | { readonly state: 'blocked'; readonly reason: 'route'; readonly route: Route };

export type BlockedAccess = Extract<EngineAccess, { readonly state: 'blocked' }>;

const PLATFORM: Route = { kind: 'unavailable', because: 'platform' };

/** What `backend` is on this PC. A verdict the product does not give (`unknown`, no ranking yet) blocks nothing. */
export function engineAccess(product: ProductSnapshot, backend: string): EngineAccess {
  const support = product.support.find((row) => row.backend === backend);
  if (support?.hardware_compatibility === 'incompatible_gpu') return { state: 'blocked', reason: 'gpu' };
  if (support?.hardware_compatibility === 'driver_too_old') return { state: 'blocked', reason: 'driver' };
  if (product.runtimes.some((runtime) => runtime.backend === backend)) return { state: 'installed' };
  const route = product.engine_ranking.engines.find((rank) => rank.backend === backend)?.route;
  if (route?.kind === 'unavailable') return { state: 'blocked', reason: 'route', route };
  if (support === undefined && product.support.length > 0) return { state: 'blocked', reason: 'route', route: PLATFORM };
  return { state: 'installable' };
}

/** Why the engine cannot run here, to read after its name: "needs a graphics card from NVIDIA." */
export function blockedWords(i18n: I18n, access: BlockedAccess): string {
  return access.reason === 'route' ? becauseWords(i18n, access.route) : i18n.t(`addModel.blocked.${access.reason}`);
}

/** An engine of the menus and filters, with what it is on this PC. */
export interface EngineOption {
  readonly backend: string;
  readonly access: EngineAccess;
}

/** The engines in the library's order for this PC, the ones that cannot run here last. */
export function engineOptions(product: ProductSnapshot): readonly EngineOption[] {
  const place = enginePlaces(product);
  return FAMILIES.flatMap((family) => family.backends)
    .map((backend) => ({ backend, access: engineAccess(product, backend) }))
    .sort((left, right) => Number(left.access.state === 'blocked') - Number(right.access.state === 'blocked') || place(left.backend) - place(right.backend));
}

/** The place of an engine in the library's ranking; one it does not rank comes after all others. */
export function enginePlaces(product: ProductSnapshot): (backend: string) => number {
  const places = new Map(product.engine_ranking.engines.map((rank) => [rank.backend, rank.place]));
  return (backend) => places.get(backend) ?? Number.MAX_SAFE_INTEGER;
}
