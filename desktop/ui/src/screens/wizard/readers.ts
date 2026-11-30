// Whether the engine that is set up can start a model file the wizard adds: a file handed to an engine
// that does not read it as it is (a GGUF file for an engine that needs a prepared pack, or its own
// format) would fail at Loading, so the model step says so first. A model that is already a row of the
// catalog is never judged by its extension: it was configured for its engine, with whatever that engine
// needs (Strata's pack among them). Pure, no words.
import type { ProductSnapshot } from '../../api';
import { readsFormat, type FormatSupport } from '../models/addModel';

/** The format of the files the wizard adds and offers: GGUF. */
export const GGUF = 'gguf';

/** What "Choose" asks for: a GGUF file, a NInfer artifact, a `.basalt` file, or a model folder. */
export type PickKind = 'gguf' | 'strata' | 'ninfer' | 'basalt' | 'folder';

/** The format of an engine that reads only its own single pack file (Basalt). */
export const BASALT_PACK = 'basalt_pack';

/**
 * What the picker of the model step asks for when the person chose `engine`: a GGUF file for an
 * engine that reads one or packs one (Strata), and while no engine was chosen; a `.ninfer` artifact for NInfer, a
 * `.basalt` file for Basalt, and a model folder for an engine that reads the Hugging Face layout
 * (vLLM, FreeToken).
 */
export function pickFor(product: { readonly support: readonly FormatSupport[] }, engine: string | null): PickKind {
  if (engine !== null && readsFormat(product.support, engine, 'strata_pack')) return 'strata';
  if (engine === null || readsFormat(product.support, engine, GGUF) || readsFormat(product.support, engine, 'gguf_single') || needsPack(product, engine)) return 'gguf';
  if (readsFormat(product.support, engine, BASALT_PACK)) return 'basalt';
  return readsFormat(product.support, engine, 'ninfer_artifact') ? 'ninfer' : 'folder';
}

/** The format of an engine that runs only models prepared into its pack (Strata). */
export const PACK = 'gguf_pack';

/**
 * Whether `engine` runs only models prepared into its pack (Strata): a GGUF file added for it gets its
 * pack when it is added (`RegisterModel`), or the reason the engine cannot run it.
 */
export function needsPack(product: { readonly support: readonly FormatSupport[] }, engine: string | null): boolean {
  return engine !== null && readsFormat(product.support, engine, PACK);
}

/**
 * The engine a file of `format` that the wizard adds would be handed to, when it cannot read it as it
 * is: `runtimeFor` takes the first engine that is set up when none reads the format. `null` when no
 * engine is set up (the step says that another way) or when one of them reads the format.
 */
export function unreadingEngine(product: ProductSnapshot, format: string = GGUF): string | null {
  const first = product.runtimes[0];
  if (first === undefined) return null;
  // A GGUF file added for an engine that packs it (Strata) is prepared when it is added.
  const reads = (backend: string): boolean => readsFormat(product.support, backend, format === 'strata' ? 'strata_pack' : format) || (format === GGUF && (needsPack(product, backend) || readsFormat(product.support, backend, 'gguf_single')));
  return product.runtimes.some((runtime) => reads(runtime.backend)) ? null : first.backend;
}
