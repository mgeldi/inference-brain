// The memory preflight of the fixture daemon. FIXTURE-ONLY — nothing here is in the production
// bundle (the dist audit finds no trace of it).
//
// Two fixture-only switches of the page's address:
//   ?preflight=block  a start whose estimate is more than the card has for it is refused with the
//                     daemon's `409` (`preflight_blocked`) and its figures; the same start with
//                     `override: true` goes ahead
//   ?preflight=warn   the same check, but the start goes ahead and its reply carries the warning
// The card is the scenario's (`?gpu=<GB>` makes it smaller), the estimate is the fixture preview's
// (`fixturePreview.ts`: the weights on disk, 2 GiB, and 16 KiB of KV cache per context token), and
// another program holds a fixed synthetic share of the card (`withOtherApps`, which the previews
// of the same page carry too, so that the profile preview and the check say the same).
//
// The real daemon blocks on the weights alone against the whole machine (docs/control-api.md); the
// fixture judges by the estimate against what is free so that the way out the mockup shows (a
// smaller memory that fits) can be drawn and tested. It is a scenario, not the daemon's rule.
import { verdictOf } from './fixturePreview';
import type { ProfilePreview } from './preview';
import { PREFLIGHT_BLOCKED, type PreflightFacts } from './preflight';
import type { ControlAction } from './types';

export const PREFLIGHT_MODES = ['off', 'block', 'warn'] as const;
export type PreflightMode = (typeof PREFLIGHT_MODES)[number];

/** What another program holds on the card in a fixture that has the check on, in MiB (6 GB). */
export const OTHER_APPS_MIB = 6 * 1024;

/** The words the daemon's `409` ends with. */
const OVERRIDE_HINT = '; send "override": true (ib switch --override) to start it anyway';
/** The words an overridden start ends its line with. */
const OVERRODE_TAIL = '; the request overrode it';

/** The mode a query string asks for; anything else is off. */
export function preflightMode(search: string): PreflightMode {
  const asked = new URLSearchParams(search).get('preflight');
  return PREFLIGHT_MODES.find((mode) => mode === asked) ?? 'off';
}

/** The reply body of a start that went ahead, as `POST /switch` writes it. */
export interface FixtureSwitchReply {
  readonly requested_model: string;
  readonly active_model: string;
  readonly fallback_cause: null;
  readonly preflight: string;
  readonly preflight_facts: PreflightFacts;
  readonly ok: true;
}

/** The refusal body, as the `409` writes it. */
export interface FixtureBlockBody {
  readonly ok: false;
  readonly error: string;
  readonly error_code: typeof PREFLIGHT_BLOCKED;
  readonly preflight_facts: PreflightFacts;
}

export type FixtureFinding =
  | { readonly kind: 'refused'; readonly body: FixtureBlockBody }
  | { readonly kind: 'warned'; readonly reply: FixtureSwitchReply };

/**
 * `preview` on a card another program holds a share of: the card less that share is what the model
 * and everything else on it can have. The model's own holding is what the rest of the card gives it, so a
 * restart is judged on the whole of it. The verdict follows the new card.
 */
export function withOtherApps(preview: ProfilePreview): ProfilePreview {
  const { total_mib: total, free_mib: free, held_by_model_mib: held } = preview.gpu;
  if (total === null) return preview;
  // A board read as it is, with the card in use and no holding named (`windows`, WDDM): nothing to add.
  if (held === null && free !== null && free < total) return preview;
  const room = Math.max(0, total - OTHER_APPS_MIB);
  const kept = Math.min(held ?? 0, room);
  const gpu = { total_mib: total, free_mib: room - kept, held_by_model_mib: held === null ? null : kept };
  return { ...preview, gpu, verdict: verdictOf(preview.estimate.total_mib, gpu) };
}

/** The figures of a check of `preview`'s launch, or `null` when the preview cannot judge it. */
function factsOf(preview: ProfilePreview): { readonly facts: PreflightFacts; readonly estimate: number; readonly available: number } | null {
  const { estimate, gpu, ram } = preview;
  if (estimate.total_mib === null || gpu.total_mib === null || gpu.free_mib === null) return null;
  const held = gpu.held_by_model_mib ?? 0;
  const available = Math.min(gpu.free_mib + held, gpu.total_mib);
  return {
    estimate: estimate.total_mib,
    available,
    facts: {
      model: preview.model,
      estimate_mib: estimate.total_mib,
      available_mib: available,
      weights_mib: estimate.weights_mib,
      vram_total_mib: gpu.total_mib,
      ram_total_mib: ram.total_mib,
      engine_holds_mib: held > 0 ? held : null,
    },
  };
}

function sentence(kind: 'blocked' | 'warned', model: string, estimate: number, available: number): string {
  const need = `it needs about ${String(estimate)} MiB of VRAM and ${String(available)} MiB are available to it`;
  return kind === 'blocked' ? `model ${model} cannot fit: ${need}` : `model ${model} may not fit: ${need}`;
}

/**
 * What the fixture daemon's memory check says of a start of `preview`'s launch: nothing when it fits
 * (or the mode is off), the warning of a start that goes ahead, or the refusal of one that does not.
 * An override turns the refusal into the start that went ahead, its line ending as the daemon's does.
 */
export function judgeStart(
  mode: PreflightMode,
  preview: ProfilePreview,
  command: Extract<ControlAction, { action: 'start_model' | 'restart' }>,
): FixtureFinding | null {
  if (mode === 'off') return null;
  const figures = factsOf(preview);
  if (figures === null || figures.estimate <= figures.available) return null;
  const model = preview.model;
  const reply = (line: string): FixtureFinding => ({
    kind: 'warned',
    reply: {
      requested_model: model,
      active_model: model,
      fallback_cause: null,
      preflight: line,
      preflight_facts: figures.facts,
      ok: true,
    },
  });
  if (mode === 'warn') return reply(sentence('warned', model, figures.estimate, figures.available));
  const refused = sentence('blocked', model, figures.estimate, figures.available);
  if (command.action === 'start_model' && command.override === true) return reply(`${refused}${OVERRODE_TAIL}`);
  return {
    kind: 'refused',
    body: { ok: false, error: `${refused}${OVERRIDE_HINT}`, error_code: PREFLIGHT_BLOCKED, preflight_facts: figures.facts },
  };
}
