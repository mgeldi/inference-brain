// What a few product actions do to the fixture's snapshot, so that a screen that asks for one sees
// its effect the way it would see the shell's: the autostart toggle moves, a saved setting is in the
// catalog's settings, the diagnostic package names what it wrote. Fixture-only (the production
// bundle has none of it), and pure: the same snapshot and action are always the same effect.
import { unknownDefault } from './fixtureDefaults';
import { doctorEffect } from './fixtureDoctor';
import { editModelEffect, setEngineEffect } from './fixtureModelDetail';
import type { JsonValue, ProductAction, ProductSnapshot } from './types';

/** What the fixture says about the diagnostic package it did not write. */
export const FIXTURE_PACKAGE_BYTES = 3_145_728;
export const FIXTURE_PACKAGE_ENTRIES = [
  'manifest.json',
  'metadata.json',
  'status.json',
  'models.json',
  'gateway.json',
  'doctor.json',
  'hardware.json',
  'configuration.json',
] as const;

export interface ActionEffect {
  /** The snapshot after the action. */
  readonly product: ProductSnapshot;
  /** The job's `result`, or `null`. */
  readonly result: unknown;
  /** The words of a failure, or `null` when the action went through. */
  readonly error: string | null;
}

/** `settings` with every key of `change` set; a `null` removes the key (`catalog::save_settings`). */
function merged(settings: Readonly<Record<string, unknown>>, change: JsonValue): Record<string, unknown> {
  if (typeof change !== 'object' || change === null || Array.isArray(change)) return { ...settings };
  const removed = new Set(Object.entries(change).flatMap(([name, value]) => (value === null ? [name] : [])));
  const kept = Object.entries(settings).filter(([name]) => !removed.has(name) && !(name in change));
  const set = Object.entries(change).filter(([, value]) => value !== null);
  return Object.fromEntries([...kept, ...set]);
}

function diagnostics(action: Extract<ProductAction, { action: 'export_diagnostics' }>): ActionEffect['result'] {
  const entries: string[] = [...FIXTURE_PACKAGE_ENTRIES];
  if (action.include_logs) entries.push('logs/daemon.log');
  if (action.include_request_history) entries.push('request-history.json');
  return {
    destination: action.destination,
    entries,
    bytes: FIXTURE_PACKAGE_BYTES,
    request_history: action.include_request_history,
    logs: action.include_logs,
  };
}

/** The effect of `action` on `product`. Actions the fixture does not play change nothing. */
export function applyAction(product: ProductSnapshot, action: ProductAction): ActionEffect {
  switch (action.action) {
    case 'set_autostart':
      return { product: { ...product, autostart_enabled: action.enabled }, result: { enabled: action.enabled }, error: null };
    case 'save_settings': {
      const refused = unknownDefault(product, action.settings);
      if (refused !== null) return { product, result: null, error: refused };
      return {
        product: { ...product, catalog: { ...product.catalog, settings: merged(product.catalog.settings, action.settings) } },
        result: { saved: true },
        error: null,
      };
    }
    case 'set_default_model':
      return product.catalog.models.some((row) => row.key === action.key)
        ? {
            product: { ...product, catalog: { ...product.catalog, settings: { ...product.catalog.settings, default_model: action.key } } },
            result: { default_model: action.key },
            error: null,
          }
        : { product, result: null, error: `model \`${action.key}\` is not registered` };
    case 'export_diagnostics':
      if (!action.destination.endsWith('.zip')) {
        return { product, result: null, error: 'The package must be written to a path that ends in .zip.' };
      }
      return { product, result: diagnostics(action), error: null };
    case 'export_catalog':
      return action.destination.trim() === ''
        ? { product, result: null, error: 'export path has no parent' }
        : { product, result: { destination: action.destination }, error: null };
    case 'edit_model': {
      const edited = editModelEffect(product, action);
      return { product: edited.product, result: edited.error === null ? { model: action.key } : null, error: edited.error };
    }
    case 'set_model_engine': {
      const moved = setEngineEffect(product, action);
      return {
        product: moved.product,
        result: moved.error === null ? { model: action.key, runtime: action.runtime, backend: moved.backend } : null,
        error: moved.error,
      };
    }
    case 'preflight':
      return doctorEffect(product, action);
    case 'store_credential':
    case 'remove_credential':
      return { product, result: { credential: action.name }, error: null };
    default:
      return { product, result: null, error: null };
  }
}
