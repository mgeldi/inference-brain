// The memory preflight's reply, as the window reads it. The daemon answers `POST /switch` with the
// sentence it has always written and, beside it, the figures of the same check as one typed object
// (`preflight_facts`, docs/control-api.md "Memory preflight"): on the `409` that refuses a launch
// that cannot fit (`error_code: "preflight_blocked"`), and on the `200` of a launch that went ahead
// with a warning (`preflight`). One file owns that contract, so the screens read both from here.
//
// Where the window finds them: a start is a product job, and its end carries the daemon's reply as
// the job's `result`. A job that succeeded carries the `200` body. A job that failed on the
// preflight's `409` carries the refusal body as its `result` beside the sentence in `error`; a
// refusal of any other kind has no such body, and the window then shows the words alone, as it
// always has. The window never reads a figure out of a sentence.
import { z } from 'zod';

import type { JobSnapshot } from './types';

const text = z
  .string()
  .nullish()
  .transform((value) => value ?? '');

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

const mib = maybe(z.number());

/** The code of the `409` that a launch which cannot fit answers with. */
export const PREFLIGHT_BLOCKED = 'preflight_blocked';

/**
 * `PreflightFacts` of `src/protocol/preflight.rs`: the model the finding is about and the host's
 * readings in MiB. A figure the host did not report is `null`, never a zero.
 */
export const PreflightFactsSchema = z.looseObject({
  model: text,
  /** What the launch is estimated to need of the card. A block rests on the totals and has none. */
  estimate_mib: mib,
  /** The device memory the new model will have once the running one let go. */
  available_mib: mib,
  /** The size on disk of the weights the launch loads. */
  weights_mib: mib,
  /** The whole card the launch is judged against. */
  vram_total_mib: mib,
  /** The whole system memory of the host. */
  ram_total_mib: mib,
  /** What the model that is about to stop holds on the card, counted as free for the new one. */
  engine_holds_mib: mib,
});

/** The `409` of a launch that cannot fit: the daemon's sentence, its code, and its figures. */
export const PreflightBlockSchema = z.looseObject({
  error: text,
  error_code: z.literal(PREFLIGHT_BLOCKED),
  preflight_facts: PreflightFactsSchema,
});

/** The `200` of a switch: only what the window reads of it. */
export const SwitchReplySchema = z.looseObject({
  preflight: maybe(z.string()),
  preflight_facts: maybe(PreflightFactsSchema),
});

export type PreflightFacts = z.output<typeof PreflightFactsSchema>;

/** A refused launch: the sentence the daemon wrote, and the figures of the check that refused it. */
export interface PreflightBlock {
  readonly words: string;
  readonly facts: PreflightFacts;
}

/** The refusal a failed job carries, or `null` when the job failed for another reason (or has no body). */
export function blockOf(job: { readonly status: JobSnapshot['status']; readonly error: string | null; readonly result?: unknown }): PreflightBlock | null {
  if (job.status !== 'failed') return null;
  const parsed = PreflightBlockSchema.safeParse(job.result);
  if (!parsed.success) return null;
  const words = parsed.data.error.trim() === '' ? (job.error ?? '') : parsed.data.error;
  return { words: words.trim(), facts: parsed.data.preflight_facts };
}

/** The sentence of a start that went ahead with a warning, or `null` when it had none to say. */
/** The figures of the warning of a start that went ahead, when the daemon wrote them; `null` otherwise. */
export function warningFactsOf(job: { readonly status: JobSnapshot['status']; readonly result?: unknown }): PreflightFacts | null {
  if (job.status !== 'succeeded') return null;
  const parsed = SwitchReplySchema.safeParse(job.result);
  return parsed.success ? (parsed.data.preflight_facts ?? null) : null;
}

export function warningOf(job: { readonly status: JobSnapshot['status']; readonly result?: unknown }): string | null {
  if (job.status !== 'succeeded') return null;
  const parsed = SwitchReplySchema.safeParse(job.result);
  const line = parsed.success ? (parsed.data.preflight ?? '').trim() : '';
  return line === '' ? null : line;
}
