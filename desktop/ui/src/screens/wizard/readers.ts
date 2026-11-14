// Whether the engine that is set up can start a model file the wizard adds: a file handed to an engine
// that does not read it as it is (a GGUF file for an engine that needs a prepared pack, or its own
// format) would fail at Loading, so the model step says so first. A model that is already a row of the
// catalog is never judged by its extension: it was configured for its engine, with whatever that engine
// needs (Strata's pack among them). Pure, no words.
import type { ProductSnapshot } from '../../api';
import { readsFormat, type FormatSupport } from '../models/addModel';

/** The format of the files the wizard adds and offers: GGUF. */
export const GGUF = 'gguf';

/** What "Choose" asks for: a GGUF file, a NInfer artifact, or a model folder. */
export type PickKind = 'gguf' | 'ninfer' | 'folder';

/**
 * What the picker of the model step asks for when the person chose `engine`: a GGUF file for an
 * engine that reads one (and while no engine was chosen), a `.ninfer` artifact for NInfer, and a
 * model folder for an engine that reads the Hugging Face layout (vLLM, FreeToken).
 */
export function pickFor(product: { readonly support: readonly FormatSupport[] }, engine: string | null): PickKind {
  if (engine === null || readsFormat(product.support, engine, GGUF)) return 'gguf';
  return readsFormat(product.support, engine, 'ninfer_artifact') ? 'ninfer' : 'folder';
}

/** The format of an engine that runs only models prepared into its pack (Strata). */
export const PACK = 'gguf_pack';

/** Whether `engine` runs only models prepared into its pack: a file added by hand cannot start on it. */
export function needsPack(product: { readonly support: readonly FormatSupport[] }, engine: string | null): boolean {
  return engine !== null && readsFormat(product.support, engine, PACK);
}

/**
 * The keys of the models the setup prepared for a pack engine: the rows of the library's pairs (a pair's
 * row is keyed by its id). A row of a pack engine with another key was added by hand and lacks the pack.
 */
export function pairKeys(product: { readonly pairs: { readonly lists: readonly { readonly top: { readonly id: string } | null; readonly alternatives: readonly { readonly id: string }[]; readonly by_engine?: readonly { readonly top: { readonly id: string }; readonly alternatives: readonly { readonly id: string }[] }[]; readonly manual: readonly { readonly id: string }[] }[] } }): ReadonlySet<string> {
  const ids = product.pairs.lists.flatMap((list) => [
    ...(list.top === null ? [] : [list.top.id]),
    ...list.alternatives.map((pair) => pair.id),
    ...(list.by_engine ?? []).flatMap((group) => [group.top.id, ...group.alternatives.map((pair) => pair.id)]),
    ...list.manual.map((pair) => pair.id),
  ]);
  return new Set(ids);
}

/**
 * The engine a file of `format` that the wizard adds would be handed to, when it cannot read it as it
 * is: `runtimeFor` takes the first engine that is set up when none reads the format. `null` when no
 * engine is set up (the step says that another way) or when one of them reads the format.
 */
export function unreadingEngine(product: ProductSnapshot, format: string = GGUF): string | null {
  const first = product.runtimes[0];
  if (first === undefined) return null;
  return product.runtimes.some((runtime) => readsFormat(product.support, runtime.backend, format)) ? null : first.backend;
}
