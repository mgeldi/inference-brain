// The default model, the fallback model and the models folder in the fixture build. The scenarios
// state them in the dashboard (`models.default_model`, `status.fallback_model`) and the folder in
// `paths.models`; the saved catalog the product snapshot holds carries them as `[settings]` keys, as
// the product service's does, so that the window reads one place and writes one. A saved choice
// moves the dashboard too, as the daemon's next catalog reload does. Fixture-only (nothing here is
// in the production bundle).
import { keyOfName } from '../lib/defaultModel';
import type { Dashboard, JsonValue, ProductSnapshot } from './types';

type Settings = Readonly<Record<string, unknown>>;

function named(settings: Settings, key: string): string | null {
  const value = settings[key];
  return typeof value === 'string' && value.trim() !== '' ? value.trim() : null;
}

/** `product` with `default_model`, `fallback_model` and `model_dir` in its settings, from what the scenario states elsewhere. */
export function withDefaultSettings(product: ProductSnapshot, dashboard: Dashboard | null): ProductSnapshot {
  const served = dashboard?.models.default_model.trim() ?? '';
  const fallback = dashboard?.status.fallback_model.trim() ?? '';
  const seed: Record<string, unknown> = {};
  if (served !== '') seed.default_model = served;
  if (fallback !== '' && fallback !== served) seed.fallback_model = fallback;
  if (product.paths.models !== '') seed.model_dir = product.paths.models;
  return { ...product, catalog: { ...product.catalog, settings: { ...seed, ...product.catalog.settings } } };
}

/** `dashboard` as the daemon serves it once it has reloaded the catalog with `settings`: the default, and the fallback (the default again when none is named). */
export function withSavedDefaults(dashboard: Dashboard, settings: Settings): Dashboard {
  const chosen = named(settings, 'default_model');
  const served = chosen ?? dashboard.models.default_model;
  const fallback = named(settings, 'fallback_model') ?? served;
  return { ...dashboard, models: { ...dashboard.models, default_model: served }, status: { ...dashboard.status, fallback_model: fallback } };
}

/** The daemon's refusal of a catalog whose `default_model` or `fallback_model` names no row, or `null` when both do. */
export function unknownDefault(product: ProductSnapshot, change: JsonValue): string | null {
  if (typeof change !== 'object' || change === null || Array.isArray(change)) return null;
  const rows = product.catalog.models.map((row) => ({ key: row.key, alias: typeof row.fields.alias === 'string' ? row.fields.alias : null }));
  for (const key of ['default_model', 'fallback_model']) {
    const name = change[key];
    if (typeof name === 'string' && keyOfName(name, rows) === null) return `unknown model: ${name}`;
  }
  return null;
}

/** `settings` after the model `removed` left the catalog: a default that named it moves to the first model left, as the catalog's own removal does. */
export function withoutDefault(settings: Settings, removed: string, left: readonly string[]): Settings {
  if (settings.default_model !== removed) return settings;
  const rest = Object.fromEntries(Object.entries(settings).filter(([name]) => name !== 'default_model'));
  return left[0] === undefined ? rest : { ...rest, default_model: left[0] };
}
