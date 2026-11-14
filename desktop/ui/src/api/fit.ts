// The `fit` of a launch, as the daemon judges it (`launcher::fit`): the verdict and the parts. A
// model row carries it (`schemas.ts` re-exports these), and so does the profile preview of a staged
// launch (`preview.ts`), which is why it stands on its own here: both read it with one schema.
import { z } from 'zod';

const num = z.number();

/** An `Option<T>` of the Rust types: absent and `null` both read as `null`. */
function maybe<T extends z.ZodType>(schema: T) {
  return schema.nullish().transform((value) => value ?? null);
}

/** A closed set of words: any other word is `unknown`. */
function word<const W extends readonly [string, ...string[]]>(words: W) {
  return z
    .string()
    .nullish()
    .transform((value): W[number] | 'unknown' => words.find((candidate) => candidate === value) ?? 'unknown');
}

// The verdict of a row's `fit`: the daemon's word, judged by the OOM preflight's rules. A
// daemon that serves no `fit` at all leaves the row's `fit` `null`, which a client reads as "not
// judged": it shows no verdict and judges nothing itself.
export const FIT_VERDICTS = ['gpu', 'system_memory', 'does_not_fit'] as const;

// The parts of a row's estimate, in MiB, placed where its launch puts them: the arithmetic of the
// daemon's `launch::estimate` over the default launch's plan, so a client that stacks the parts of a
// resident launch has the row's `vram_estimate_mib`. The card's share of an offloading launch's
// weights is no figure the daemon has, and stays `null`; its cache at the launch's precision, its
// projector on the card, and the engine's allowance stand on the card. `projector_mib` is `null`
// for a launch that loads a projector whose file the daemon could not weigh, and then the row has
// no estimate at all and its verdict is `unknown`.
export const FitSplitSchema = z.object({
  weights_gpu_mib: maybe(num),
  weights_ram_mib: maybe(num),
  kv_mib: maybe(num),
  projector_mib: maybe(num),
  overhead_mib: maybe(num),
});

// The `fit` object of a model row: the verdict the daemon judged, and the parts it judged. The card
// it judged against stands once in the list (`fit_machine`), not on every row.
export const FitSchema = z.object({
  verdict: word(FIT_VERDICTS),
  split: maybe(FitSplitSchema),
  // A placed Pack row whose launch charges more Windows commit than is free: it may start, with almost no reservation left.
  commit_tight: maybe(z.object({ needs_mib: num, free_mib: num })).optional(),
  // A placed Pack row that states less screen reserve than the setup writes for this card: the verdict stays.
  reserve_short: maybe(z.object({ stated_mib: num, floor_mib: num })).optional(),
});
