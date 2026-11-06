// The words of a removal the product service refused, in the window's language. A failed job carries
// a stable `error_code` in its `result` (`job_result` of src/product/error.rs): the refusal that models
// run on the engine carries their names (as many as the service names) and their whole count. The
// service's own sentence, which names files, paths and the loader, is never shown here.
import { z } from 'zod';

import type { JobSnapshot } from '../../api';
import type { I18n, MessageKey } from '../../i18n';

const KEYS = {
  runtime_in_use: 'engines.remove.refusal.inUse',
  configured_files: 'engines.remove.refusal.files',
  configured_in_overlay: 'engines.remove.refusal.inOverlay',
  configured_shadowed: 'engines.remove.refusal.inOwnCatalog',
  configured_unreadable: 'engines.remove.refusal.unreadable',
} as const satisfies Record<string, MessageKey>;

/** A code the window has words for. */
export type Code = keyof typeof KEYS;

const Result = z.object({
  error_code: z.string(),
  models: z.array(z.string()).optional(),
  total: z.number().optional(),
});

export interface RemovalRefusal {
  readonly words: string;
  /** The line that says what to do next: only the refusal that names models has one. */
  readonly hint: string | null;
}

function isCode(code: string): code is Code {
  return Object.hasOwn(KEYS, code);
}

/** What a failed job states of its own refusal: the code, the rows it names, and the whole count. */
function stated(job: JobSnapshot | null): { readonly code: Code; readonly models: readonly string[]; readonly total: number } | null {
  if (job === null || job.status === 'succeeded') return null;
  const parsed = Result.safeParse(job.result);
  if (!parsed.success || !isCode(parsed.data.error_code)) return null;
  const models = parsed.data.models ?? [];
  return { code: parsed.data.error_code, models, total: parsed.data.total ?? models.length };
}

/**
 * The code of the refusal the failed job `job` states, and the window has words for; `null` for a
 * failure it has none for. A refusal with a code is the product's own verdict — models run on the
 * engine, the entry is in a file this app does not edit — so saying it again changes nothing.
 */
export function refusalCode(job: JobSnapshot | null): Code | null {
  return stated(job)?.code ?? null;
}

/**
 * How many models run on the engine, when the failed job `job` states that they do (`runtime_in_use`);
 * `null` for any other failure. The count is the service's whole count, not the rows it names.
 */
export function inUseTotal(job: JobSnapshot | null): number | null {
  const statedBy = stated(job);
  return statedBy?.code === 'runtime_in_use' ? statedBy.total : null;
}

/** The rows the service names, and the count it left out: "a, b and 2 more". */
function namedRows(i18n: I18n, models: readonly string[], total: number): string {
  const more = Math.max(0, total - models.length);
  const list = models.join(', ');
  return more === 0 ? list : `${list} ${i18n.tn('engines.remove.refusal.inUseMore', more)}`;
}

/**
 * The refusal the failed job `job` states, in `i18n`'s language; `null` when the job states none this
 * build has words for, which is when the caller shows what the service said. The service names the rows
 * of the catalog by their key; `modelNames` is what the window knows of them — the name a person meets
 * on the Models screen — and a key it does not know stands by its key.
 */
export function removalRefusal(
  job: JobSnapshot | null,
  i18n: I18n,
  modelNames: ReadonlyMap<string, string> = new Map<string, string>(),
): RemovalRefusal | null {
  const statedBy = stated(job);
  if (statedBy === null) return null;
  if (statedBy.code !== 'runtime_in_use') return { words: i18n.dynamic(KEYS[statedBy.code]), hint: null };
  const names = namedRows(i18n, statedBy.models.map((key) => modelNames.get(key) ?? key), statedBy.total);
  return {
    words: i18n.t('engines.remove.refusal.inUse', { names }),
    hint: i18n.t('engines.remove.refusal.inUseHint'),
  };
}
