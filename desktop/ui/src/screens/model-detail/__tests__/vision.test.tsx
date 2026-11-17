import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { JobId, ProductAction, VisionOffer } from '../../../api';
import { NBSP, createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import type { Outcome } from '../../models/jobs';
import { bytesText } from '../../models/words';
import { barOf, type BarInput } from '../bar';
import { VisionControl } from '../ChoiceControls';
import { changesOf } from '../changes';
import { saveChanges, type Run } from '../saveChanges';
import { NOTHING_STAGED, changeKinds, editsOf } from '../staging';
import type { Held } from '../useApply';
import type { ModelDetail } from '../useModelDetail';
import { visionOf, type VisionLine, type VisionState } from '../vision';
import { changeText } from '../words';

// The "Understand images" row: the state table of the design over its two facts (whether the launch
// reads images now, and what the switch stands on), the row drawn in each state in both languages,
// and the apply: the edit, the images switch, the phase while the picture reader comes down.

const BYTES = 907_543_520;
const en = createI18n('en');
const de = createI18n('de');

// llama.cpp's reader stands on the card for as long as the model runs; Strata's starts with the first picture.
const HERE = { bytes: BYTES, here: true, on_demand: false, on_processor: false } as const;
const TO_FETCH = { bytes: BYTES, here: false, on_demand: false, on_processor: false } as const;
const HERE_DEMAND = { bytes: BYTES, here: true, on_demand: true, on_processor: false } as const;
const TO_FETCH_DEMAND = { bytes: BYTES, here: false, on_demand: true, on_processor: false } as const;
const offer = (switchWord: VisionOffer['switch'], can: boolean | null, reader: VisionOffer['reader'] = null): VisionOffer => ({ switch: switchWord, can, reader });

interface Case {
  readonly name: string;
  readonly reads: boolean | null;
  readonly offer: VisionOffer | null;
  readonly line: VisionLine;
  /** The switch: `null` for none, else whether it shows on. */
  readonly on: boolean | null;
  readonly size: number | null;
}

// The table of the design (section 4.2), one row each.
const TABLE: readonly Case[] = [
  { name: 'reads images', reads: true, offer: offer('projector', true, HERE), line: 'on', on: true, size: BYTES },
  { name: 'reads images, the size is not known', reads: true, offer: offer('projector', true, { bytes: null, here: true, on_demand: false, on_processor: false }), line: 'description', on: true, size: null },
  { name: 'reads images, the reader starts on demand', reads: true, offer: offer('projector', true, HERE_DEMAND), line: 'onDemand', on: true, size: BYTES },
  { name: 'reads images, on demand, the size is not known', reads: true, offer: offer('projector', true, { bytes: null, here: true, on_demand: true, on_processor: false }), line: 'onDemand', on: true, size: null },
  { name: 'off, reader here, on demand', reads: false, offer: offer('projector', true, HERE_DEMAND), line: 'offDemand', on: false, size: BYTES },
  { name: 'off, reader to fetch, on demand', reads: false, offer: offer('projector', true, TO_FETCH_DEMAND), line: 'offFetchDemand', on: false, size: BYTES },
  { name: 'off, an on-demand reader of no known size that is not here', reads: false, offer: offer('projector', true, { bytes: null, here: false, on_demand: true, on_processor: false }), line: 'offSearch', on: false, size: null },
  { name: 'off, reader here', reads: false, offer: offer('projector', true, HERE), line: 'off', on: false, size: BYTES },
  { name: 'off, reader to fetch', reads: false, offer: offer('projector', true, TO_FETCH), line: 'offFetch', on: false, size: BYTES },
  { name: 'off, reader to look for', reads: false, offer: offer('projector', true), line: 'offSearch', on: false, size: null },
  { name: 'off, reader to look for, the model is not known to read images', reads: false, offer: offer('projector', null), line: 'offSearch', on: false, size: null },
  { name: 'off, a reader of no known size that is not here', reads: false, offer: offer('projector', true, { bytes: null, here: false, on_demand: false, on_processor: false }), line: 'offSearch', on: false, size: null },
  { name: 'off, flag engine', reads: false, offer: offer('flag', true), line: 'description', on: false, size: null },
  { name: 'off, flag engine that cannot tell', reads: false, offer: offer('flag', null), line: 'offFlag', on: false, size: null },
  { name: 'on, flag engine', reads: true, offer: offer('flag', true), line: 'description', on: true, size: null },
  { name: 'the engine cannot', reads: false, offer: offer('none', null), line: 'engineNone', on: null, size: null },
  { name: 'the engine decides', reads: null, offer: offer('own', null), line: 'absent', on: null, size: null },
  { name: 'the service lists no offer for the row: live, with the neutral line', reads: false, offer: null, line: 'description', on: false, size: null },
  { name: 'a word of an engine this build does not know', reads: false, offer: offer('unknown', null), line: 'absent', on: null, size: null },
  { name: 'the launch does not resolve: off, and live', reads: null, offer: offer('projector', true, HERE), line: 'off', on: false, size: BYTES },
];

describe('the state table of the images row', () => {
  for (const row of TABLE) {
    it(row.name, () => {
      const state = visionOf(row.reads, row.offer, null);
      expect(state.line).toBe(row.line);
      expect(state.hasSwitch).toBe(row.on !== null);
      expect(state.on).toBe(row.on ?? false);
      expect(state.size).toBe(row.size);
    });
  }

  it('gives every model that can read images a switch, on and off, whatever the reader is', () => {
    for (const reader of [HERE, TO_FETCH, { bytes: null, here: false, on_demand: false, on_processor: false }, { bytes: null, here: true, on_demand: false, on_processor: false }, null]) {
      for (const reads of [true, false, null]) {
        for (const can of [true, null]) {
          expect(visionOf(reads, offer('projector', can, reader), null).hasSwitch, JSON.stringify([reader, reads, can])).toBe(true);
        }
      }
    }
    for (const reads of [true, false, null]) expect(visionOf(reads, offer('flag', true), null).hasSwitch).toBe(true);
  });

  it('gives no switch to an engine that cannot and one that decides', () => {
    for (const reads of [true, false, null]) {
      expect(visionOf(reads, offer('none', null), null).hasSwitch).toBe(false);
      expect(visionOf(reads, offer('own', null), null).hasSwitch).toBe(false);
    }
    // A model that is said to read none still has a switch: a template that names no image proves nothing, and "on" looks for a reader.
    expect(visionOf(false, offer('projector', false), null).hasSwitch).toBe(true);
    expect(visionOf(true, offer('projector', false), null).hasSwitch).toBe(true);
  });

  it('shows the staged choice, and fetches only for an on that has a reader to fetch', () => {
    const fetching = visionOf(false, offer('projector', true, TO_FETCH), true);
    expect(fetching).toMatchObject({ on: true, reads: false, line: 'on', fetch: BYTES, reader: BYTES });
    expect(visionOf(false, offer('projector', true, TO_FETCH_DEMAND), true)).toMatchObject({ on: true, line: 'onDemand', fetch: BYTES });
    expect(visionOf(false, offer('projector', true, HERE), true).fetch).toBeNull();
    expect(visionOf(false, offer('projector', true), true).fetch).toBeNull();
    expect(visionOf(false, offer('flag', true), true).fetch).toBeNull();
    // Off never fetches, and a row that reads already has what it needs.
    expect(visionOf(true, offer('projector', true, TO_FETCH), false)).toMatchObject({ on: false, fetch: null });
    expect(visionOf(true, offer('projector', true, TO_FETCH), true).fetch).toBeNull();
  });

  it('puts the staged switch back to the line of the state it has', () => {
    expect(visionOf(true, offer('projector', true, HERE), false)).toMatchObject({ on: false, reads: true, line: 'off' });
    expect(visionOf(false, offer('projector', true, TO_FETCH), null).line).toBe('offFetch');
  });
});

// --- the row drawn ------------------------------------------------------------------------------------

function detailOf(vision: VisionState, busy = false): ModelDetail {
  return { vision, baseline: {}, apply: { busy }, setVision: () => undefined } as unknown as ModelDetail;
}

function draw(vision: VisionState, language: 'en' | 'de' = 'en', busy = false): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <VisionControl detail={detailOf(vision, busy)} />
    </I18nProvider>,
  );
}

/** The switch of the markup when it cannot be changed. */
const SWITCH_OFF = /<button[^>]*role="switch"[^>]*\sdisabled=""/;

/** The words of `html`: its tags gone, its entities as the characters they stand for. */
function textOf(html: string): string {
  return html.replace(/<[^>]*>/g, '').replace(/&#x27;/g, "'").replace(/&amp;/g, '&');
}

/** The words a state says, with the size filled, in a language. */
function wordsOf(row: Case, language: 'en' | 'de'): string {
  const text = language === 'en' ? en : de;
  const state = visionOf(row.reads, row.offer, null);
  return text.dynamic(`modelDetail.vision.${state.line}`, state.size === null ? {} : { size: bytesText(state.size, text) });
}

describe('the images row, in each state', () => {
  for (const language of ['en', 'de'] as const) {
    for (const row of TABLE) {
      it(`${row.name}, ${language}: the switch and the line`, () => {
        const html = draw(visionOf(row.reads, row.offer, null), language);
        expect(textOf(html)).toContain(wordsOf(row, language));
        expect(html.includes('role="switch"')).toBe(row.on !== null);
        if (row.on !== null) {
          expect(html).toContain(`aria-checked="${String(row.on)}"`);
          expect(html).not.toMatch(SWITCH_OFF);
        }
        // Nothing of the placeholder is left standing.
        expect(html).not.toContain('{size}');
      });
    }
  }

  it('names the size in the lines that say it, as the product counts a file', () => {
    expect(bytesText(BYTES, en)).toBe(`865.5${NBSP}MB`);
    expect(textOf(draw(visionOf(false, offer('projector', true, TO_FETCH), null)))).toContain(`Switching on fetches the picture reader (865.5${NBSP}MB)`);
    expect(textOf(draw(visionOf(false, offer('projector', true, HERE), null), 'de'))).toContain(`Eingeschaltet braucht der Bildleser 865,5${NBSP}MB GPU-Speicher`);
  });

  it('names no GPU memory for a reader that starts on demand: only what it fetches', () => {
    // What a standing reader takes on the card, in either of its forms: a figure, or "that much".
    const memory = /MB of GPU memory|that much GPU memory|MB GPU-Speicher|so viel GPU-Speicher/;
    for (const language of ['en', 'de'] as const) {
      for (const state of [visionOf(true, offer('projector', true, HERE_DEMAND), null), visionOf(false, offer('projector', true, HERE_DEMAND), null), visionOf(false, offer('projector', true, TO_FETCH_DEMAND), null)]) {
        const words = textOf(draw(state, language));
        expect(words, `${language} ${state.line}`).not.toMatch(memory);
        expect(words, `${language} ${state.line}`).toMatch(language === 'en' ? /starts with the first picture and holds no GPU memory otherwise/ : /mit dem ersten Bild und belegt sonst keinen GPU-Speicher/);
      }
    }
    expect(textOf(draw(visionOf(false, offer('projector', true, TO_FETCH_DEMAND), null)))).toContain(`Off. Switching on fetches the picture reader (865.5${NBSP}MB); it starts with the first picture and holds no GPU memory otherwise.`);
    expect(textOf(draw(visionOf(false, offer('projector', true, TO_FETCH_DEMAND), null), 'de'))).toContain(`Aus. Beim Einschalten wird der Bildleser geladen (865,5${NBSP}MB); er startet mit dem ersten Bild und belegt sonst keinen GPU-Speicher.`);
    // A reader that stands on the card says what it takes there.
    expect(textOf(draw(visionOf(true, offer('projector', true, HERE), null)))).toContain(`takes 865.5${NBSP}MB of GPU memory`);
  });

  it('turns the switch off while a save is on its way', () => {
    expect(draw(visionOf(false, offer('projector', true, TO_FETCH), null), 'en', true)).toMatch(SWITCH_OFF);
  });

  it('draws nothing of a switch for the two that have none, and their words are the catalog’s', () => {
    expect(textOf(draw(visionOf(false, offer('none', null), null)))).toContain('This engine does not read images.');
    expect(textOf(draw(visionOf(null, offer('own', null), null)))).toContain('No switch: this engine decides by the model whether it reads images.');
    expect(textOf(draw(visionOf(false, offer('own', null), null), 'de'))).toContain('Kein Schalter: Diese Engine entscheidet anhand des Modells, ob sie Bilder liest.');
  });
});

// --- staging and the bar ------------------------------------------------------------------------------

describe('the images switch is a staged change, never a typed edit', () => {
  it('is no knob edit, and it is a change of its own kind', () => {
    expect(editsOf({ ...NOTHING_STAGED, vision: true }, null, null)).toEqual([]);
    expect(changeKinds([], { ...NOTHING_STAGED, vision: true })).toEqual(['vision']);
    expect(changeKinds([], { ...NOTHING_STAGED, vision: null })).toEqual([]);
  });

  it('says "Images on" and "Images off", and for an on that fetches, what it fetches', () => {
    const base = { from: null, to: '', preset: null, thinking: null };
    expect(changeText(en, { ...base, kind: 'vision', vision: true })).toBe('Images on');
    expect(changeText(en, { ...base, kind: 'vision', vision: false })).toBe('Images off');
    expect(changeText(en, { ...base, kind: 'vision', vision: true, fetch: `865.5${NBSP}MB` })).toBe(`Images on · fetches 865.5${NBSP}MB`);
    expect(changeText(de, { ...base, kind: 'vision', vision: true, fetch: `865,5${NBSP}MB` })).toBe(`Bilder an · lädt 865,5${NBSP}MB`);
    expect(changeText(de, { ...base, kind: 'vision', vision: false })).toBe('Bilder aus');
  });

  it('puts the size of the reader that is fetched into the change the bar lists', () => {
    const state = visionOf(false, offer('projector', true, TO_FETCH), true);
    const detail = { edits: [], staged: { ...NOTHING_STAGED, vision: true }, baseline: null, identity: { name: null, alias: null }, vision: state };
    const words = changesOf(en, detail as unknown as Parameters<typeof changesOf>[1]).map((change) => changeText(en, change));
    expect(words).toEqual([`Images on · fetches 865.5${NBSP}MB`]);
    const here = changesOf(en, { ...detail, vision: visionOf(false, offer('projector', true, HERE), true) } as unknown as Parameters<typeof changesOf>[1]);
    expect(here.map((change) => changeText(en, change))).toEqual(['Images on']);
  });
});

const BAR: BarInput = {
  running: true,
  changes: [{ kind: 'vision', from: null, to: '', preset: null, thinking: null, vision: true, fetch: `865.5${NBSP}MB` }],
  nofit: false,
  phase: { kind: 'idle' },
  restart: { kind: 'known', ms: 35_000 },
  savesConversation: true,
  engine: 'Strata',
};

describe('the bar of a staged images switch', () => {
  it('says what the apply fetches and, before anything happens, that a running model restarts', () => {
    const bar = barOf(en, BAR);
    expect(bar.lead).toBe(`Images on · fetches 865.5${NBSP}MB`);
    expect(bar.rest).toBe(`restart about 35${NBSP}s · memory is saved first`);
    expect(bar.applyLabel).toBe('apply');
    expect(bar.canApply).toBe(true);
    const german = barOf(de, { ...BAR, changes: [{ kind: 'vision', from: null, to: '', preset: null, thinking: null, vision: true, fetch: `865,5${NBSP}MB` }] });
    expect(german.lead).toBe(`Bilder an · lädt 865,5${NBSP}MB`);
    expect(german.rest).toContain('Neustart etwa');
    const idle = barOf(en, { ...BAR, running: false, restart: { kind: 'next-start' } });
    expect(idle.rest).toBe('used at the next start of this model');
    expect(idle.applyLabel).toBe('save');
  });

  it('shows the picture reader coming down: the words, the progress and no way to apply again', () => {
    const bar = barOf(en, { ...BAR, phase: { kind: 'fetching', done: 300 * 1024 * 1024, total: BYTES } });
    expect(bar.tone).toBe('busy');
    expect(bar.lead).toBe(`Images on · fetches 865.5${NBSP}MB`);
    expect(bar.rest).toBe(`Downloading the picture reader · 300.0${NBSP}MB of 865.5${NBSP}MB`);
    expect(bar.progress).toBeCloseTo((300 * 1024 * 1024 * 100) / BYTES, 5);
    expect(bar.canApply).toBe(false);
    expect(bar.applyLabel).toBe('saving');
    expect(barOf(de, { ...BAR, phase: { kind: 'fetching', done: 0, total: BYTES } }).rest).toBe(`Bildleser wird geladen · 0${NBSP}B von 865,5${NBSP}MB`);
    expect(barOf(en, { ...BAR, phase: { kind: 'restarting' } }).progress).toBeNull();
  });

  it('tells a refusal in the page’s words, with the way out where there is one', () => {
    const refused = (failure: 'no_projector_found' | 'vision_encoder_missing' | 'download'): ReturnType<typeof barOf> => barOf(en, { ...BAR, phase: { kind: 'vision-failed', failure, applied: false } });
    expect(refused('no_projector_found')).toMatchObject({
      tone: 'failed',
      rest: 'No picture reader was found for this model. Choose its projector file (mmproj-….gguf).',
      chooseFile: true,
      canApply: true,
    });
    expect(refused('vision_encoder_missing')).toMatchObject({
      rest: 'This Strata install has no picture reader program (strata-vision). Reinstall Strata under Engines, then switch images on.',
      chooseFile: false,
    });
    expect(refused('download')).toMatchObject({ rest: 'Downloading the picture reader failed. Details are in the logs.', chooseFile: false });
    expect(barOf(de, { ...BAR, phase: { kind: 'vision-failed', failure: 'no_projector_found', applied: false } }).rest).toBe('Für dieses Modell wurde kein Bildleser gefunden. Die Projektor-Datei (mmproj-….gguf) wählen.');
    expect(barOf(de, { ...BAR, phase: { kind: 'vision-failed', failure: 'download', applied: false } }).rest).toBe('Der Bildleser ließ sich nicht laden. Details stehen in den Logs.');
    expect(barOf(en, BAR).chooseFile).toBe(false);
  });
});

// --- the apply ----------------------------------------------------------------------------------------

interface Played {
  readonly calls: ProductAction[];
  readonly said: Held[];
  readonly started: JobId[];
}

/** `saveChanges` against a fake `run` that answers each action by its name. */
async function play(
  input: Parameters<typeof saveChanges>[2],
  answers: Readonly<Record<string, Outcome>> = {},
): Promise<Played & { readonly saved: boolean }> {
  const played: Played = { calls: [], said: [], started: [] };
  const run: Run = (action, started) => {
    played.calls.push(action);
    started?.('job-7');
    played.started.push('job-7');
    return Promise.resolve(answers[action.action] ?? { ok: true, words: '', result: null });
  };
  const saved = await saveChanges(run, (held) => played.said.push(held), input);
  return { ...played, saved: saved.kind === 'done' };
}

const FIELDS = { profile: { kv: { k: 'q8_0', v: 'q8_0' } } };

describe('the apply: the edit, then the images switch', () => {
  it('sends the edit first and the switch after it', async () => {
    const out = await play({ key: 'm', fields: FIELDS, vision: { on: true, fetch: null, looks: false } });
    expect(out.calls.map((call) => call.action)).toEqual(['edit_model', 'set_vision']);
    expect(out.calls[1]).toEqual({ action: 'set_vision', key: 'm', on: true });
    expect(out.said).toEqual([{ kind: 'saving' }]);
    expect(out.saved).toBe(true);
  });

  it('sends no edit for a switch alone, and no switch for an edit alone', async () => {
    const alone = await play({ key: 'm', fields: {}, vision: { on: false, fetch: null, looks: false } });
    expect(alone.calls).toEqual([{ action: 'set_vision', key: 'm', on: false }]);
    const edit = await play({ key: 'm', fields: FIELDS, vision: null });
    expect(edit.calls.map((call) => call.action)).toEqual(['edit_model']);
  });

  it('says the picture reader comes down while "on" fetches it, with the job once it is known', async () => {
    const out = await play({ key: 'm', fields: {}, vision: { on: true, fetch: BYTES, looks: false } });
    expect(out.said).toEqual([
      { kind: 'saving' },
      { kind: 'fetching', job: null, total: BYTES },
      { kind: 'fetching', job: 'job-7', total: BYTES },
    ]);
    expect(out.saved).toBe(true);
  });

  it('has no fetching phase for "off", even where a reader would be fetched', async () => {
    const out = await play({ key: 'm', fields: {}, vision: { on: false, fetch: BYTES, looks: false } });
    expect(out.said).toEqual([{ kind: 'saving' }]);
  });

  it('sends the file the person chose along with the switch', async () => {
    const out = await play({ key: 'm', fields: {}, vision: { on: true, file: '/models/mmproj-F16.gguf', fetch: null, looks: false } });
    expect(out.calls).toEqual([{ action: 'set_vision', key: 'm', on: true, file: '/models/mmproj-F16.gguf' }]);
  });

  it('stops at an edit that is refused: the switch is not sent', async () => {
    const out = await play({ key: 'm', fields: FIELDS, vision: { on: true, fetch: null, looks: false } }, { edit_model: { ok: false, words: 'refused', result: null } });
    expect(out.calls.map((call) => call.action)).toEqual(['edit_model']);
    expect(out.said.at(-1)).toEqual({ kind: 'save-failed', words: 'refused' });
    expect(out.saved).toBe(false);
  });

  it('names the refusal of the switch by its code, and any other failure as an error', async () => {
    const refusal = (code: string): Record<string, Outcome> => ({ set_vision: { ok: false, words: 'words', result: { error_code: code, model: 'm' } } });
    const none = await play({ key: 'm', fields: {}, vision: { on: true, fetch: null, looks: false } }, refusal('no_projector_found'));
    expect(none.said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'no_projector_found', applied: false });
    expect(none.saved).toBe(false);
    const encoder = await play({ key: 'm', fields: {}, vision: { on: true, fetch: null, looks: false } }, refusal('vision_encoder_missing'));
    expect(encoder.said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'vision_encoder_missing', applied: false });
    const other = await play({ key: 'm', fields: {}, vision: { on: true, fetch: null, looks: false } }, { set_vision: { ok: false, words: 'checksum', result: null } });
    expect(other.said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'error', applied: false });
    const unknown = await play({ key: 'm', fields: {}, vision: { on: true, fetch: null, looks: false } }, refusal('something_new'));
    expect(unknown.said.at(-1)).toEqual({ kind: 'vision-failed', failure: 'error', applied: false });
  });
});
