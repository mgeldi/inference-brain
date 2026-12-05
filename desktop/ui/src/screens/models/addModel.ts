// The "Add a model" form as data: what the person typed, what is wrong with it, and the draft that
// `register_model` takes. The shell checks the path against the disk (a job that fails says so in
// its own words); this file only refuses what can be known before asking: an empty path, an empty
// name, no engine, a context that is not a whole number above zero.
import { isModelId, releaseArgs } from './vllmReleases';
import type { ModelDraft, RuntimeRegistration } from '../../api';
import type { MessageKey } from '../../i18n';

/** The context a new row starts with, in tokens; the model page changes it. The action needs a number. */
export const DEFAULT_CONTEXT = '32768';

/** The largest context the catalog's `u32` field holds. */
const MAX_CONTEXT = 4_294_967_295;
/** A catalog key may be this long (the daemon's limit is 96 bytes). */
const MAX_KEY_LENGTH = 64;

export interface AddForm {
  readonly path: string;
  readonly modelRef?: string | null;
  readonly name: string;
  readonly runtimeId: string;
  readonly context: string;
}

export type AddField = 'path' | 'name' | 'engine' | 'context';
export type AddErrors = Partial<Record<AddField, MessageKey>>;

/** What a backend can read, by the words of the support table. */
export interface FormatSupport {
  readonly backend: string;
  readonly model_formats: readonly string[];
}

/**
 * The last part of a path, without its extension: a name to start from. An extension begins with a
 * letter (`.gguf`, `.ninfer`); a dot before a digit is part of the name, as in a folder `qwen3-0.6b`,
 * which read "qwen3-0".
 */
export function nameFrom(path: string): string {
  const last = path.trim().replace(/[\\/]+$/, '').split(/[\\/]/).pop() ?? '';
  const dot = last.lastIndexOf('.');
  return dot > 0 && /^[a-z]/i.test(last.slice(dot + 1)) ? last.slice(0, dot) : last;
}

/** The last part of a path, the file's own name: what a sentence names instead of the whole path. */
export function nameOfPath(path: string): string {
  return path.trim().replace(/[\\/]+$/, '').split(/[\\/]/).pop() ?? '';
}

/** A catalog key made from a name: lower case, letters and digits, single dashes; made unique with a number. */
export function keyOf(name: string, taken: ReadonlySet<string>): string {
  const base =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, MAX_KEY_LENGTH)
      .replace(/-+$/g, '') || 'model';
  if (!taken.has(base)) return base;
  for (let n = 2; ; n += 1) {
    const candidate = `${base}-${String(n)}`;
    if (!taken.has(candidate)) return candidate;
  }
}

/** The extension of a file path (`gguf`), or `null` for a folder or a name without one. */
export function extensionOf(path: string): string | null {
  const last = path.trim().split(/[\\/]/).pop() ?? '';
  const dot = last.lastIndexOf('.');
  return dot > 0 && dot < last.length - 1 ? last.slice(dot + 1).toLowerCase() : null;
}

/**
 * A runtime as the engine picker names it: its label, and the version after it unless the label
 * already says it (the product service registers labels like `llama.cpp cuda (b11960)`).
 */
export function runtimeChoice(runtime: RuntimeRegistration): string {
  if (runtime.version === '' || runtime.label.includes(runtime.version)) return runtime.label;
  return `${runtime.label} ${runtime.version}`;
}

/**
 * Whether `backend` reads files of `format` (an extension, `gguf`) as they are: one of the formats
 * its support row names is that code (`gguf`, whatever the case of the extension). A row that is more
 * than the code (`gguf_pack`: a GGUF with a compatible pack, MTP files, a tokenizer and an expert
 * profile) names a format that needs more than the file.
 */
export function readsFormat(support: readonly FormatSupport[], backend: string, format: string): boolean {
  return support.some((entry) => entry.backend === backend && entry.model_formats.some((code) => code === format.toLowerCase()));
}

/**
 * What a person picks for a model of `backend`: a folder for an engine that reads model folders and
 * no file format (vLLM). A mixed-format engine uses the archived artifact’s extension. "Choose file…" of an archived card
 * asks for this, so a folder engine's card never comes back pointing at a file it cannot read.
 */
export function pickKindFor(support: readonly FormatSupport[], backend: string, artifact?: string): 'file' | 'folder' {
  const formats = support.find((entry) => entry.backend === backend)?.model_formats ?? [];
  if (artifact !== undefined && formats.includes('gguf') && formats.some((code) => FOLDER_FORMATS.includes(code))) {
    return extensionOf(artifact) === 'gguf' ? 'file' : 'folder';
  }
  const folders = formats.length > 0 && formats.every((code) => FOLDER_FORMATS.includes(code));
  return folders ? 'folder' : 'file';
}

/** The format codes of a model folder. */
const FOLDER_FORMATS: readonly string[] = ['hf_directory', 'ftw_directory'];

/**
 * The format codes of the support matrix a file of this extension is: a GGUF is `gguf`, and a NInfer
 * artifact (`.ninfer`) is `ninfer_artifact` and a Basalt pack (`.basalt`) is `basalt_pack`, codes
 * that are not their extension, as FreeToken's `.ftw` is `ftw_directory`. A path with no extension is
 * a model folder, which a Hugging Face folder engine or FreeToken reads (`row_format` of
 * `set_engine.rs`). Any other extension stands for the code of its own name.
 */
function formatsOf(extension: string | null): readonly string[] {
  if (extension === null) return ['hf_directory', 'ftw_directory'];
  if (extension === 'ninfer') return ['ninfer_artifact'];
  if (extension === 'strata') return ['strata_pack'];
  if (extension === 'basalt') return ['basalt_pack'];
  return extension === 'ftw' ? ['ftw_directory'] : [extension];
}

/**
 * The runtime to preselect for `path`: the first installed one whose backend reads the file's
 * format (a folder: the first that reads folders), else the first installed one. `null`
 * when none is installed.
 */
export function runtimeFor(
  path: string,
  runtimes: readonly RuntimeRegistration[],
  support: readonly FormatSupport[],
): string | null {
  const format = extensionOf(path);
  const codes = formatsOf(format);
  const readers = runtimes.filter((runtime) => codes.some((code) => readsFormat(support, runtime.backend, code)));
  return readers[0]?.id ?? (format === 'strata' ? null : runtimes[0]?.id ?? null);
}

function contextOf(text: string): number | null {
  const cleaned = text.replace(/[\s,_]/g, '');
  if (!/^\d+$/.test(cleaned)) return null;
  const value = Number(cleaned);
  return value > 0 && value <= MAX_CONTEXT ? value : null;
}

/** What is wrong with the form, by field; an empty object is a form that can be sent. */
export function errorsOf(form: AddForm, runtimes: readonly RuntimeRegistration[]): AddErrors {
  const remote = form.modelRef != null;
  return {
    ...(form.modelRef != null && !isModelId(form.modelRef.trim()) ? { path: 'models.addSheet.needModelId' as const } : {}),
    ...(!remote && form.path.trim() === '' ? { path: 'models.addSheet.needPath' as const } : {}),
    ...(form.name.trim() === '' ? { name: 'models.addSheet.needName' as const } : {}),
    ...(runtimes.some((runtime) => runtime.id === form.runtimeId) ? {} : { engine: 'models.addSheet.needEngine' as const }),
    ...(contextOf(form.context) === null ? { context: 'models.addSheet.needContext' as const } : {}),
  };
}

/** The action's draft for a form that has no errors; `null` for one that has. */
export function draftOf(
  form: AddForm,
  runtimes: readonly RuntimeRegistration[],
  taken: ReadonlySet<string>,
): ModelDraft | null {
  const runtime = runtimes.find((candidate) => candidate.id === form.runtimeId);
  const context = contextOf(form.context);
  const name = form.name.trim();
  if (runtime === undefined || context === null || name === '') return null;
  const reference = form.modelRef?.trim() ?? null;
  if (reference !== null && (runtime.backend !== 'vllm' || !isModelId(reference))) return null;
  if (reference === null && form.path.trim() === '') return null;
  return {
    key: keyOf(name, taken),
    display_name: name,
    backend: runtime.backend,
    runtime_id: runtime.id,
    artifact: reference === null ? form.path.trim() : '',
    model_ref: reference,
    context,
    fields: reference === null ? {} : { args: releaseArgs(reference) },
  };
}

/**
 * The card a refused file already belongs to (`model_file_taken`, the result of the failed job), by
 * its key; `null` for any other refusal. The window names the card itself: the service's sentence
 * is English and names the key.
 */
export function holderOf(result: unknown): string | null {
  const { code, model } = codeOf(result);
  return code === 'model_file_taken' && typeof model === 'string' ? model : null;
}

/** The GGUF architecture named by a FreeToken registration refusal. */
export function freeTokenRefusalOf(result: unknown): string | null {
  if (typeof result !== 'object' || result === null || Reflect.get(result, 'error_code') !== 'freetoken_gguf_architecture') return null;
  const architecture: unknown = Reflect.get(result, 'architecture');
  return typeof architecture === 'string' ? architecture : null;
}

/** The faults of a file named like a GGUF that is none, or not a whole one (`model_file::soundness`). */
export const FILE_FAULTS = ['empty', 'not_gguf', 'unreadable', 'truncated', 'adapter_only'] as const;
export type FileFault = (typeof FILE_FAULTS)[number];

/**
 * What is wrong with a refused file (`model_file_unsound`), as the word the window says in
 * its own language; `null` for any other refusal.
 */
export function faultOf(result: unknown): FileFault | null {
  const { code } = codeOf(result);
  const fault: unknown = typeof result === 'object' && result !== null ? Reflect.get(result, 'fault') : null;
  return code === 'model_file_unsound' ? (FILE_FAULTS.find((known) => known === fault) ?? null) : null;
}

/**
 * The GGUF model file a refused folder holds (`model_folder_holds_gguf`): the engine chosen
 * reads model folders, and the window offers the file with an engine that reads GGUF files instead.
 */
export function folderGgufOf(result: unknown): string | null {
  const { code } = codeOf(result);
  const file: unknown = typeof result === 'object' && result !== null ? Reflect.get(result, 'file') : null;
  return code === 'model_folder_holds_gguf' && typeof file === 'string' && file !== '' ? file : null;
}

/** The refusal code a failed action's result states (`error_code`), `null` where it states none. */
export function errorCodeOf(result: unknown): string | null {
  const { code } = codeOf(result);
  return typeof code === 'string' ? code : null;
}

function codeOf(result: unknown): { readonly code: unknown; readonly model: unknown } {
  if (typeof result !== 'object' || result === null) return { code: null, model: null };
  return { code: Reflect.get(result, 'error_code'), model: Reflect.get(result, 'model') };
}
