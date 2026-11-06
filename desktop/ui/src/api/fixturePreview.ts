// The fixture's answer of the profile preview: the scenario's preview document, moved by the edits
// the window stages. FIXTURE-ONLY — nothing here is in the production bundle, and the dist audit
// finds no trace of it (the sentinel lives in `fixtureOptions.ts`).
//
// The formula is the daemon's published estimate of a row that has never run (`launch::estimate`):
// the weights on disk, the fixed 2 GiB allowance for the engine's context and buffers, and 16 KiB
// of KV cache per context token. A `context_per_slot` edit therefore moves the cache and the total,
// and the verdict follows it over the scenario's card; every other edit moves the knob's value
// alone, and an edit of a knob a raw argument holds stages the one-time argv diff.
//
// It reads no catalog text, no engine knob table and no machine, and computes no locked reason, no
// struck flag and no warning: the shapes come from the generated scenario file, and the truth of a
// real row is the shell's answer, which is `desktop::preview` in the library.
import type { ArgvDiff, GpuFacts, KnobEdit, ProfilePreview, Verdict } from './preview';
import { ENGINE_ALLOWANCE_MIB, TOKENS_PER_KV_MIB } from './preview';

/**
 * The bytes of a cache type, over the bytes of f16: the ggml block of the type, as the library's
 * table states it (`launch::kv_precision`: `q8_0` is 17 of 32 bytes, `q4_0` 9 of 32). `null` for a
 * word the table does not name, which is an unknown and never a stand-in for f16.
 */
export function cacheBytes(type: string): number | null {
  switch (type) {
    case 'f32':
      return 2;
    case 'f16':
    case 'bf16':
      return 1;
    case 'q8_0':
      return 17 / 32;
    case 'q4_0':
      return 9 / 32;
    default:
      return null;
  }
}

/** The cache of `to` over the cache of `from`, both by their blocks; `null` when either is unknown. */
export function cacheRatio(to: string | null, from: string | null): number | null {
  if (to === null) return 1;
  const bytes = cacheBytes(to);
  if (bytes === null) return null;
  const was = from === null ? 1 : (cacheBytes(from) ?? 1);
  return bytes / was;
}

/**
 * The verdict the card gives a total: over the whole card is `nofit`, over what the launch will
 * have is `tight`, else `fits`. A total the estimate does not give says nothing.
 *
 * `autoFit` is the launch that leaves the layer count to the engine: it moves layers to system
 * memory until the card holds the launch rather than failing the start, which is the library's rule
 * for it (`desktop::preview::verdict`), so past the card it is `tight` and not `nofit`.
 */
export function verdictOf(totalMib: number | null, gpu: GpuFacts, autoFit = false): Verdict {
  if (totalMib === null || gpu.total_mib === null || gpu.free_mib === null) return { state: 'unknown' };
  const available = Math.min(gpu.free_mib + (gpu.held_by_model_mib ?? 0), gpu.total_mib);
  if (totalMib > gpu.total_mib) {
    return autoFit ? { state: 'tight', free_mib: available } : { state: 'nofit', shortfall_mib: totalMib - gpu.total_mib };
  }
  if (totalMib > available) return { state: 'tight', free_mib: available };
  return { state: 'fits', free_mib: available };
}

/**
 * The fixture's preview of `modelKey` with `edits` staged, built from the scenario's preview
 * document. FIXTURE-ONLY, and the formula is the daemon's published estimate for a row that has
 * never run (`launch::estimate`) at the calibration: the weights on disk, the fixed 2 GiB
 * allowance, and 16 KiB of KV cache per context token — so a `context_per_slot` edit moves the
 * cache and the total, and the verdict follows. Every other edit moves the knob's value and
 * nothing else, and an edit of a knob a raw argument holds stages the one-time argv diff the
 * library would report.
 *
 * The figures the library works out of the launch's plan and the model file are NOT modelled
 * here, because a fixture has neither: the cache types (a `kv.k` / `kv.v` edit, the Simple
 * presets' choice, scales the cache by the bytes of the ggml block, q8_0 to 0.53125 of an f16
 * cache; a type the engine's table does not name leaves the cache unknown), the model's own
 * dimensions (the layers, key/value heads and head sizes the real cache is sized from, which the
 * 16 KiB a token stands in for) and the vision projector (the size of the `mmproj` a launch loads
 * onto the card; a launch that keeps it in system memory, and one that names none, stand for 0). A
 * fixture row therefore shows the plain 16 KiB a token and a projector of 0; the real row's
 * numbers come from `profile_preview`.
 *
 * It reads no catalog text, no engine table and no machine: the shapes come from the scenario file,
 * which is generated from the daemon's fixture rows. The truth of a row is the shell's answer, and
 * only the library computes the locked reasons, the struck flags and the warnings.
 */
export function fixturePreview(
  document: ProfilePreview,
  modelKey: string,
  edits: readonly KnobEdit[],
): ProfilePreview {
  const context = (document.estimate.kv_mib ?? 0) * TOKENS_PER_KV_MIB;
  const staged = new Map(edits.map((edit) => [edit.field, edit.value]));
  const edited = Number(staged.get('context_per_slot'));
  const sized = Number.isInteger(edited) && edited > 0 ? Math.floor(edited / TOKENS_PER_KV_MIB) : context / TOKENS_PER_KV_MIB;
  // The cache of the type the launch caches at, over the cache of the type the row has: the ratio of
  // the ggml blocks, the same table `launch::kv_precision` reads. A word the table does not name
  // leaves the cache **unknown**, which is never counted as f16.
  const statedType = (name: string): string | null => document.knobs.find((knob) => knob.name === name)?.value ?? null;
  const to = staged.get('kv.k') ?? staged.get('kv.v') ?? staged.get('kv') ?? null;
  const from = statedType('kv.k') ?? statedType('kv.v') ?? statedType('kv');
  const ratio = cacheRatio(to, from);
  const kvMib = ratio === null ? null : Math.floor(sized * ratio);
  const weights = document.estimate.weights_mib;
  const engineMib = weights === null ? 0 : ENGINE_ALLOWANCE_MIB;
  const totalMib = weights === null || kvMib === null ? null : weights + engineMib + kvMib;
  const estimate = { ...document.estimate, kv_mib: kvMib, engine_mib: engineMib, total_mib: totalMib };
  const knobs = document.knobs.map((knob) => {
    const value = staged.get(knob.name);
    if (value === undefined) return knob;
    return { ...knob, value, source: knob.source ?? ('row' as const) };
  });
  const held = staged.size === 0 ? document.lift_required : diffOf(document, knobs, staged);
  return {
    ...document,
    model: modelKey,
    estimate,
    verdict: verdictOf(totalMib, document.gpu, staged.get('placement.mode') === 'fit'),
    knobs,
    lift_required: held,
  };
}

/** The one-time argv diff the fixture stages for an edit of a knob a raw argument holds. */
function diffOf(
  document: ProfilePreview,
  knobs: ProfilePreview['knobs'],
  staged: Map<string, string>,
): ArgvDiff | null {
  for (const name of staged.keys()) {
    const knob = knobs.find((candidate) => candidate.name === name);
    if (knob?.gate.state === 'set_by_raw') {
      const arg = knob.gate.arg;
      const value = staged.get(name) ?? '';
      const token = `${arg} ${value}`;
      return { from: [arg, value], to: [], lifted: [token] };
    }
  }
  return document.lift_required;
}
