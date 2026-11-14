// A Strata card whose row names no pack ("Startet so nicht") is finished in one press: the row is
// added again as it stands (`register_model` of the same key replaces it), and the add prepares the
// pack its engine starts from (`service::strata_own`) or says why Strata cannot run the file. Pure, no
// words.
import type { JsonValue, ModelDraft, ProductSnapshot } from '../../api';

type CatalogSummary = ProductSnapshot['catalog']['models'][number];

/** The draft that adds the row `row` again, every field it has kept. */
export function finishDraft(row: CatalogSummary): ModelDraft {
  return {
    key: row.key,
    display_name: row.display_name,
    backend: row.backend,
    runtime_id: row.runtime_id,
    artifact: row.artifact,
    model_ref: row.model_ref ?? null,
    context: row.context,
    // The catalog's own row, as JSON: the fields the window was given are what it sends back.
    fields: row.fields as JsonValue,
  };
}

/** Why Strata cannot run a file it was given (`strata_cannot_run`): its own path or another architecture. */
export type StrataRefusal = 'own_path' | 'architecture';

/** The refusal of a failed add whose engine is Strata, from the job's result; `null` for every other end. */
export function strataRefusalOf(result: unknown): { readonly reason: StrataRefusal; readonly architecture: string } | null {
  if (typeof result !== 'object' || result === null) return null;
  if (Reflect.get(result, 'error_code') !== 'strata_cannot_run') return null;
  const reason: unknown = Reflect.get(result, 'reason');
  const architecture: unknown = Reflect.get(result, 'architecture');
  if (reason !== 'own_path' && reason !== 'architecture') return null;
  return { reason, architecture: typeof architecture === 'string' && architecture !== '' ? architecture : '?' };
}
