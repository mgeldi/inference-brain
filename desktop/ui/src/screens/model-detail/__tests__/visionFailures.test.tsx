import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { JobId, JsonValue, ProductAction, VisionOffer } from '../../../api';
import { NBSP, createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import type { Outcome } from '../../models/jobs';
import { applyChanges, type Steps } from '../applyChanges';
import { barOf, type BarInput } from '../bar';
import { VisionControl } from '../ChoiceControls';
import { saveChanges, type Run, type VisionStep } from '../saveChanges';
import type { Held } from '../useApply';
import type { ModelDetail } from '../useModelDetail';
import { visionOf } from '../vision';

// How the images switch fails, and what the page says and does then: a failed download is a failed
// download and nothing else is, a cancel says nothing, and an edit that was saved is applied all the
// same. A reader that has to be looked for shows it until its bytes come. A row the product's summary
// does not list is read from its engine, and claims nothing where nothing is known.

const BYTES = 907_543_520;
const en = createI18n('en');
const de = createI18n('de');

const FIELDS = { profile: { kv: { k: 'q8_0', v: 'q8_0' } } };
const ON: VisionStep = { on: true, fetch: null, looks: false };
const OFF: VisionStep = { on: false, fetch: null, looks: false };

const ok: Outcome = { ok: true, words: '', result: null, status: 'succeeded', stage: 'complete' };
const failedAt = (stage: NonNullable<Outcome['stage']>, result: unknown = null): Outcome => ({ ok: false, words: 'words', result, status: 'failed', stage });
const cancelled: Outcome = { ok: false, words: 'operation cancelled', result: null, status: 'cancelled', stage: 'downloading' };

/** `saveChanges` and `applyChanges` against a fake `run` that answers each action by its name. */
function runOf(answers: Readonly<Record<string, Outcome>>, log: string[]): Run {
  return (action: ProductAction, started?: (job: JobId) => void) => {
    log.push(action.action);
    started?.('job-9');
    return Promise.resolve(answers[action.action] ?? ok);
  };
}

async function save(vision: VisionStep, answer: Outcome, fields: JsonValue = {}): Promise<{ readonly saved: Awaited<ReturnType<typeof saveChanges>>; readonly said: Held[]; readonly log: string[] }> {
  const said: Held[] = [];
  const log: string[] = [];
  const saved = await saveChanges(runOf({ set_vision: answer }, log), (held) => said.push(held), { key: 'm', fields, vision });
  return { saved, said, log };
}

// --- what failed ---------------------------------------------------------------------------------------

describe('a failed images switch is told by what failed', () => {
  it('names a failed download only when the job failed while the file was on its way', async () => {
    for (const stage of ['downloading', 'verifying', 'publishing'] as const) {
      const out = await save(ON, failedAt(stage));
      expect(out.said.at(-1), stage).toEqual({ kind: 'vision-failed', failure: 'download', applied: false });
    }
    // Any other stage, and a switch OFF, is no download: the product's general words.
    expect((await save(ON, failedAt('queued'))).said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'error', applied: false });
    expect((await save(ON, failedAt('preflight'))).said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'error', applied: false });
    expect((await save(OFF, failedAt('downloading'))).said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'error', applied: false });
    expect((await save(ON, { ok: false, words: '', result: null })).said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'error', applied: false });
  });

  it('names the refusals the page words, by their code, whatever the stage', async () => {
    const refused = (code: string): Outcome => failedAt('queued', { error_code: code, model: 'm' });
    expect((await save(ON, refused('no_projector_found'))).said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'no_projector_found', applied: false });
    expect((await save(ON, refused('vision_encoder_missing'))).said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'vision_encoder_missing', applied: false });
    // A code this build has no words for is an error, never a refusal sentence of another kind.
    expect((await save(ON, refused('vision_no_switch'))).said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'error', applied: false });
    expect((await save(ON, refused('something_new'))).said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'error', applied: false });
  });

  it('says nothing of a cancel: the page is idle and what was staged stays', async () => {
    const out = await save(ON, cancelled);
    expect(out.said.at(-1)).toEqual({ kind: 'idle' });
    expect(out.saved).toEqual({ kind: 'refused' });
  });

  it('words each failure: its own sentence, or the general one with the logs on offer', () => {
    const bar = (failure: 'no_projector_found' | 'vision_encoder_missing' | 'download' | 'error', applied = false, language = en) =>
      barOf(language, { ...BAR, phase: { kind: 'vision-failed', failure, applied } });
    expect(bar('error')).toMatchObject({ tone: 'failed', rest: 'An error occurred. Details are in the logs.', openLogs: true, chooseFile: false });
    expect(bar('error', false, de).rest).toBe('Ein Fehler ist aufgetreten. Details stehen in den Logs.');
    expect(bar('download')).toMatchObject({ rest: 'Downloading the picture reader failed. Details are in the logs.', openLogs: true });
    expect(bar('no_projector_found')).toMatchObject({ chooseFile: true, openLogs: false });
    expect(bar('vision_encoder_missing')).toMatchObject({ chooseFile: false, openLogs: false });
    expect(barOf(en, BAR).openLogs).toBe(false);
  });
});

const BAR: BarInput = {
  running: true,
  changes: [{ kind: 'vision', from: null, to: '', preset: null, thinking: null, vision: true, fetch: null }],
  nofit: false,
  phase: { kind: 'idle' },
  restart: { kind: 'known', ms: 35_000 },
  savesConversation: true,
  engine: 'Strata',
};

// --- a saved edit is applied all the same --------------------------------------------------------------

interface Played {
  readonly events: string[];
  readonly result: boolean;
}

/** An apply of `fields` and `vision` on a model that does (`running`) or does not run, the switch answered by `answer`. */
async function apply(running: boolean, vision: VisionStep | null, answer: Outcome, fields: JsonValue = FIELDS, restartWith: 'started' | 'unchanged' | 'refused' = 'started'): Promise<Played> {
  const events: string[] = [];
  const steps: Steps = {
    run: runOf({ set_vision: answer }, events),
    say: (held) => events.push(`say ${held.kind}${held.kind === 'vision-failed' ? ` ${held.failure} applied=${String(held.applied)}` : ''}`),
    saved: (keepImages) => events.push(`saved keepImages=${String(keepImages)}`),
    restart: () => {
      events.push('restart');
      return Promise.resolve(restartWith === 'refused' ? { kind: 'refused', words: 'no memory' } : { kind: restartWith });
    },
    toast: (kind) => events.push(`toast ${kind}`),
  };
  const result = await applyChanges(steps, { key: 'm', name: 'M', fields, restart: running, vision });
  return { events, result };
}

describe('an images switch that fails after the edit was saved', () => {
  it('applies the edit as it would have: it is read back, the running model restarts, and the page says what was applied', async () => {
    const out = await apply(true, ON, failedAt('queued', { error_code: 'no_projector_found' }));
    expect(out.events).toEqual([
      'say saving',
      'edit_model',
      'set_vision',
      'saved keepImages=true',
      'say restarting',
      'restart',
      'say vision-failed no_projector_found applied=true',
      'toast restarted',
    ]);
    // Not everything asked for went through: "Save and start" must not go on as if it had.
    expect(out.result).toBe(false);
  });

  it('saves for the next start a model that does not run, and still says the switch is the one thing not done', async () => {
    const out = await apply(false, ON, failedAt('verifying'));
    expect(out.events).toEqual(['say saving', 'edit_model', 'set_vision', 'saved keepImages=true', 'say vision-failed download applied=true', 'toast saved']);
    expect(out.result).toBe(false);
  });

  it('retains a partial-save error if the previously running model switched away before restart', async () => {
    const out = await apply(true, ON, failedAt('verifying'), FIELDS, 'unchanged');
    expect(out.events.slice(-2)).toEqual(['say vision-failed download applied=true', 'toast saved']);
    expect(out.result).toBe(false);
  });

  it('keeps the switch staged and says nothing for a cancel, the rest being applied', async () => {
    const out = await apply(true, ON, cancelled);
    expect(out.events).toEqual(['say saving', 'edit_model', 'set_vision', 'saved keepImages=true', 'say restarting', 'restart', 'say idle', 'toast restarted']);
    expect(out.result).toBe(false);
  });

  it('applies nothing and restarts nothing when only the switch was asked for and it fails', async () => {
    const out = await apply(true, ON, failedAt('queued'), {});
    expect(out.events).toEqual(['say saving', 'set_vision', 'say vision-failed error applied=false']);
    expect(out.result).toBe(false);
  });

  it('is an ordinary apply when everything goes through: the edit, the switch, the restart, all of it read back', async () => {
    const out = await apply(true, ON, ok);
    expect(out.events).toEqual(['say saving', 'edit_model', 'set_vision', 'saved keepImages=false', 'say restarting', 'restart', 'say idle', 'toast restarted']);
    expect(out.result).toBe(true);
  });

  it('keeps the restart refusal in front of the failed switch: the settings are saved, the model runs the old ones', async () => {
    const out = await apply(true, ON, failedAt('queued'), FIELDS, 'refused');
    expect(out.events.at(-1)).toBe('say restart-failed');
    expect(out.result).toBe(false);
  });

  it('says in the bar that the other changes are applied and the switch is not, with why, and keeps the switch changeable', () => {
    const partly = barOf(en, { ...BAR, phase: { kind: 'vision-failed', failure: 'no_projector_found', applied: true } });
    expect(partly.rest).toBe('The other changes are applied; images were not switched. No picture reader was found for this model. Choose its projector file (mmproj-….gguf).');
    expect(partly).toMatchObject({ tone: 'failed', chooseFile: true, canApply: true });
    expect(barOf(de, { ...BAR, phase: { kind: 'vision-failed', failure: 'error', applied: true } }).rest).toBe(
      'Die übrigen Änderungen sind übernommen; Bilder wurden nicht umgeschaltet. Ein Fehler ist aufgetreten. Details stehen in den Logs.',
    );
    // Where nothing else was applied, the sentence stands alone.
    expect(barOf(en, { ...BAR, phase: { kind: 'vision-failed', failure: 'error', applied: false } }).rest).toBe('An error occurred. Details are in the logs.');
  });
});

// --- a reader that has to be looked for ----------------------------------------------------------------

const offer = (word: VisionOffer['switch'], reader: VisionOffer['reader'] = null): VisionOffer => ({ switch: word, can: true, reader });

describe('a reader that is looked for shows it until its bytes come', () => {
  it('knows when "on" has to look: a reader nobody has named, or one of no known size that is not here', () => {
    expect(visionOf(false, offer('projector'), true)).toMatchObject({ looks: true, fetch: null });
    expect(visionOf(false, offer('projector', { bytes: null, here: false, on_demand: false, on_processor: false }), true)).toMatchObject({ looks: true, fetch: null });
    expect(visionOf(false, offer('projector', { bytes: BYTES, here: false, on_demand: false, on_processor: false }), true)).toMatchObject({ looks: false, fetch: BYTES });
    expect(visionOf(false, offer('projector', { bytes: BYTES, here: true, on_demand: false, on_processor: false }), true)).toMatchObject({ looks: false, fetch: null });
    expect(visionOf(false, offer('flag'), true).looks).toBe(false);
    expect(visionOf(false, offer('projector'), null).looks).toBe(false);
    expect(visionOf(true, offer('projector'), false).looks).toBe(false);
  });

  it('shows the fetching phase at once, with no size, and the job as soon as it is known', async () => {
    const out = await save({ on: true, fetch: null, looks: true }, ok);
    expect(out.said).toEqual([{ kind: 'saving' }, { kind: 'fetching', job: null, total: null }, { kind: 'fetching', job: 'job-9', total: null }]);
    // "Off" looks for nothing.
    expect((await save({ on: false, fetch: null, looks: true }, ok)).said).toEqual([{ kind: 'saving' }]);
  });

  it('says it is looking until the job reports how many bytes come, then how far they have', () => {
    const looking = barOf(en, { ...BAR, phase: { kind: 'fetching', done: 0, total: null } });
    expect(looking).toMatchObject({ tone: 'busy', rest: 'Looking for the picture reader…', progress: null, canApply: false });
    expect(barOf(de, { ...BAR, phase: { kind: 'fetching', done: 0, total: null } }).rest).toBe('Bildleser wird gesucht …');
    const coming = barOf(en, { ...BAR, phase: { kind: 'fetching', done: 1024 * 1024 * 400, total: BYTES } });
    expect(coming.rest).toBe(`Downloading the picture reader · 400.0${NBSP}MB of 865.5${NBSP}MB`);
    expect(coming.progress).toBeGreaterThan(40);
  });
});

// --- a row the summary does not list -------------------------------------------------------------------

function draw(vision: ReturnType<typeof visionOf>): string {
  const detail = { vision, baseline: {}, apply: { busy: false }, setVision: () => undefined } as unknown as ModelDetail;
  return renderToStaticMarkup(
    <I18nProvider language="en">
      <VisionControl detail={detail} />
    </I18nProvider>,
  );
}

describe('a row with no offer is read from its engine, and claims nothing it cannot know', () => {
  it('is a live switch with the neutral line for the engines that can read images, never "decides by the model"', () => {
    for (const kind of ['llama-cpp', 'strata', 'ninfer', 'basalt', 'a-new-engine', '']) {
      for (const reads of [true, false]) {
        const state = visionOf(reads, null, null, kind);
        expect(state, `${kind} ${String(reads)}`).toMatchObject({ hasSwitch: true, on: reads, line: 'description' });
        const html = draw(state);
        expect(html).toContain('role="switch"');
        expect(html).not.toContain('decides by the model');
      }
    }
    expect(visionOf(false, null, true, 'llama-cpp')).toMatchObject({ on: true, looks: true });
  });

  it('keeps the sentences of an engine that decides itself or reads nothing, whether or not the service lists the row', () => {
    for (const kind of ['vllm', 'freetoken']) expect(visionOf(null, null, null, kind)).toMatchObject({ hasSwitch: false, line: 'absent' });
    // PolyStrata reads none.
    expect(visionOf(false, null, null, 'polystrata')).toMatchObject({ hasSwitch: false, line: 'engineNone' });
    // Edge0 reads images, its reader on the processor: a switch, and the line that says where the reader runs (`visionEdge0.test.tsx`).
    expect(visionOf(false, null, null, 'edge0')).toMatchObject({ hasSwitch: true, line: 'offProcessor' });
    // The offer says it, whatever the kind of an older window thought.
    expect(visionOf(false, offer('own'), null, 'llama-cpp')).toMatchObject({ hasSwitch: false, line: 'absent' });
  });

  it('draws no state at all where the launch says nothing and nobody lists the row: no switch, and the engine does not say', () => {
    const state = visionOf(null, null, null, 'llama-cpp');
    expect(state).toMatchObject({ hasSwitch: false, line: 'unknown', on: false });
    const html = draw(state);
    expect(html).not.toContain('role="switch"');
    expect(html).toContain('This engine does not say whether the picture reader is on.');
    expect(html).not.toContain('decides by the model');
  });

  it('still takes a listed row for what its offer says when the launch does not resolve', () => {
    expect(visionOf(null, offer('projector', { bytes: BYTES, here: true, on_demand: false, on_processor: false }), null, 'llama-cpp')).toMatchObject({ hasSwitch: true, on: false, line: 'off' });
  });
});
