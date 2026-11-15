import { beforeEach, describe, expect, it } from 'vitest';

import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { modelPreview } from '../../../api/fixtureModelDetail';
import type { Dashboard } from '../../../api';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import { createI18n } from '../../../i18n';
import { CHOICE_FIELDS, PRESET_IDS, presetOf, presetOffer, presetsUnset, type PresetId } from '../choices';
import { KNOB } from '../knobs';
import { draftLayersNote, noHeadWords, presetHelper } from '../words';

// The presets of the Simple view follow the model file (Task PR1): a file that carries the MTP head
// gets the look-ahead in **all three** presets — it costs no answer quality, only memory, and the
// memory verdict beside the page already says when the memory does not fit — and a file without one,
// or a file the library cannot read, gets it in none of them. What the presets do is said in words
// that match, in both languages, and the page says in one line when the file has no head.

let ready: Scenario;
let document: ProfilePreview;
let dashboard: Dashboard;

beforeEach(async () => {
  ready = await loadScenario('ready');
  if (ready.preview === null || ready.dashboard === null) throw new Error('the ready scenario has no preview');
  document = ready.preview;
  dashboard = ready.dashboard;
});

function preview(modelKey = 'aster-35b-a3b', edits: readonly KnobEdit[] = []): ProfilePreview {
  return modelPreview(document, { modelKey, edits, product: ready.product, dashboard, search: '' });
}

/** The bundle a preset is for a model whose file says `mtpHead`, on an engine that takes every knob. */
function bundle(id: PresetId, mtpHead: boolean | null): readonly KnobEdit[] {
  const offer = presetOffer(preview(), id, mtpHead);
  if (!offer.ok) throw new Error(`a llama.cpp row takes every knob of ${id} (blocked on ${offer.knob})`);
  return offer.edits;
}

const written = (edits: readonly KnobEdit[]): string[] => edits.map((edit) => `${edit.field}=${edit.value}`);
const value = (edits: readonly KnobEdit[], field: string): string | null => edits.find((edit) => edit.field === field)?.value ?? null;

const en = createI18n('en');
const de = createI18n('de');

describe('a model whose file has the MTP head', () => {
  it('gets the look-ahead in every preset, at a depth that rises from Quality to Speed', () => {
    for (const [id, depth] of [['quality', '2'], ['balanced', '3'], ['speed', '5']] as const) {
      const edits = bundle(id, true);
      expect(value(edits, KNOB.speculativeMode), id).toBe('mtp');
      expect(value(edits, KNOB.speculativeDepth), id).toBe(depth);
    }
  });

  it('keeps Quality at the full-precision cache and the two others at the compact one', () => {
    expect(written(bundle('quality', true))).toEqual(['kv.k=f16', 'kv.v=f16', 'speculative.mode=mtp', 'speculative.depth=2']);
    expect(written(bundle('balanced', true))).toEqual(['kv.k=q8_0', 'kv.v=q8_0', 'speculative.mode=mtp', 'speculative.depth=3']);
    expect(written(bundle('speed', true))).toEqual(['kv.k=q8_0', 'kv.v=q8_0', 'speculative.mode=mtp', 'speculative.depth=5']);
  });

  it('is asked for a launch that looks ahead back out of the same file, and Quality is not read as Balanced', () => {
    const exact = preview('aster-35b-a3b', [
      { field: KNOB.kvK, value: 'f16' },
      { field: KNOB.kvV, value: 'f16' },
      { field: KNOB.speculativeMode, value: 'mtp' },
      { field: KNOB.speculativeDepth, value: '2' },
    ]);
    expect(presetOf(exact, true)).toBe('quality');
    const compact = preview('aster-35b-a3b', [
      { field: KNOB.kvK, value: 'q8_0' },
      { field: KNOB.kvV, value: 'q8_0' },
      { field: KNOB.speculativeMode, value: 'mtp' },
      { field: KNOB.speculativeDepth, value: '3' },
    ]);
    expect(presetOf(compact, true)).toBe('balanced');
  });
});

describe('a model whose file has no MTP head, and one the library cannot read', () => {
  it('asks for no look-ahead in any preset, and names no depth', () => {
    for (const mtpHead of [false, null] as const) {
      for (const id of PRESET_IDS) {
        const edits = bundle(id, mtpHead);
        expect(value(edits, KNOB.speculativeMode), `${String(mtpHead)} ${id}`).toBe('off');
        expect(value(edits, KNOB.speculativeDepth), `${String(mtpHead)} ${id}`).toBeNull();
      }
    }
  });

  it('differs from a model with the head in the look-ahead only, never in the cache', () => {
    for (const id of PRESET_IDS) {
      const plain = bundle(id, false);
      const read = bundle(id, null);
      expect(written(read), id).toEqual(written(plain));
      expect(value(plain, KNOB.kvK), id).toBe(value(bundle(id, true), KNOB.kvK));
      expect(value(plain, KNOB.kvV), id).toBe(value(bundle(id, true), KNOB.kvV));
    }
  });

  it('reads a launch that looks ahead as no preset at all, and one that does not as its cache', () => {
    const ahead = preview('aster-35b-a3b', [
      { field: KNOB.kvK, value: 'f16' },
      { field: KNOB.kvV, value: 'f16' },
      { field: KNOB.speculativeMode, value: 'mtp' },
      { field: KNOB.speculativeDepth, value: '2' },
    ]);
    expect(presetOf(ahead, false)).toBeNull();
    expect(presetOf(ahead, null)).toBeNull();

    const plain = preview('aster-35b-a3b', [
      { field: KNOB.kvK, value: 'f16' },
      { field: KNOB.kvV, value: 'f16' },
      { field: KNOB.speculativeMode, value: 'off' },
    ]);
    expect(presetOf(plain, false)).toBe('quality');
    expect(presetOf(plain, null)).toBe('quality');
  });

  it('says so under the presets, and only when the file was read', () => {
    expect(en.t('modelDetail.preset.noMtp')).toBe('This model file has no look-ahead head (MTP).');
    expect(de.t('modelDetail.preset.noMtp')).toBe('Diese Modelldatei hat keinen Vorausschau-Kopf (MTP).');
    // A launch with `--spec 4` and no head drafts by prompt lookup, and the page says so.
    expect(noHeadWords(en, false, '4')).toContain('up to 4 tokens ahead from text already in the conversation');
    expect(noHeadWords(de, false, '4')).toContain('bis zu 4 Token voraus');
    expect(noHeadWords(en, false, null)).toBe('This model file has no look-ahead head (MTP).');
    expect(noHeadWords(en, true, '4')).toBeNull();
    expect(noHeadWords(en, null, '4')).toBeNull();
    // Strata's start with its draft layers (a complete `--mtp` folder) says it looks ahead with them,
    // whatever the file's own head: the words follow the line the model starts with.
    expect(noHeadWords(en, false, '4', true)).toContain('draft layers (MTP)');
    expect(noHeadWords(de, false, '4', true)).toContain('Entwurfsschichten (MTP)');
    expect(noHeadWords(de, false, '4', true)).not.toContain('keinen Vorausschau-Kopf');
  });

  it('says what is missing, not that the file has no head, for a row whose setup would add draft layers', () => {
    const mtp = { pairId: 'swift', bytes: 4.9 * 1024 ** 3, draftLayers: true };
    // An offer of another switch (Swift IQ3_XXS has no draft layers): there is nothing to warn of.
    const other = { pairId: 'swift-xxs', bytes: 0, draftLayers: false };
    // (a) No MTP to add: a file without a head is the cause, and no note is drawn, whatever the offer.
    expect(noHeadWords(en, false, null, false, false)).toBe('This model file has no look-ahead head (MTP).');
    expect(draftLayersNote(en, true, false, null)).toBeNull();
    expect(draftLayersNote(en, true, false, other)).toBeNull();
    // (b) A setup that adds draft layers is on offer and the running launch loads none: the head of the
    // page says so in one sentence that holds for a row never set up and for one whose folder broke, and
    // the sentence about the file says nothing, with or without prompt lookup.
    expect(draftLayersNote(en, true, false, mtp)).toBe('This model runs without its draft layers (MTP) and is slower.');
    expect(draftLayersNote(de, true, false, mtp)).toBe('Dieses Modell läuft ohne seine Entwurfsschichten (MTP) und ist langsamer.');
    expect(noHeadWords(en, false, null, false, true)).toBeNull();
    expect(noHeadWords(en, false, '4', false, true)).toBeNull();
    // Not running: the page cannot know how the next start goes, so it does not warn.
    expect(draftLayersNote(en, false, false, mtp)).toBeNull();
    // (c) Running with draft layers: unchanged, no note, and the words of the line that loads them.
    expect(draftLayersNote(en, true, true, mtp)).toBeNull();
    expect(noHeadWords(en, false, '4', true, true)).toContain('draft layers (MTP)');
  });
});

describe('the presets of an engine that does not bundle these settings', () => {
  it('stay locked with their reason, with a head and without one', () => {
    for (const mtpHead of [true, false, null] as const) {
      const offer = presetOffer(preview('cinder-27b-awq'), 'balanced', mtpHead);
      expect(offer.ok, String(mtpHead)).toBe(false);
      if (!offer.ok) expect(offer.why.kind, String(mtpHead)).toBe('absent');
    }
  });

  it('are all offered on an engine that takes every knob they state', () => {
    for (const mtpHead of [true, false, null] as const) {
      for (const id of PRESET_IDS) expect(presetOffer(preview(), id, mtpHead).ok, `${String(mtpHead)} ${id}`).toBe(true);
    }
  });

  it('touch the cache, the look-ahead and its depth, and nothing else', () => {
    for (const field of [KNOB.kvK, KNOB.kvV, KNOB.speculativeMode, KNOB.speculativeDepth]) {
      expect(CHOICE_FIELDS, field).toContain(field);
    }
    expect(CHOICE_FIELDS).not.toContain(KNOB.context);
  });
});

describe('what the presets say they do', () => {
  it('names the look-ahead only for a file that has the head, in both languages', () => {
    expect(presetHelper(en, 'quality', true)).toBe('A full-precision memory cache, with look-ahead (MTP). The most exact answers, fast.');
    expect(presetHelper(de, 'quality', true)).toBe('Ein Gedächtnis-Cache in voller Genauigkeit, mit Vorausschau (MTP). Die genauesten Antworten, schnell.');
    expect(presetHelper(en, 'balanced', true)).toContain('look-ahead (MTP)');
    expect(presetHelper(en, 'speed', true)).toContain('further ahead');
  });

  it('drops the look-ahead from the words when the file has no head, and from the unknown file too', () => {
    expect(presetHelper(en, 'quality', false)).toBe('A full-precision memory cache. The most exact answers.');
    expect(presetHelper(de, 'quality', false)).toBe('Ein Gedächtnis-Cache in voller Genauigkeit. Die genauesten Antworten.');
    expect(presetHelper(en, 'balanced', false)).toBe('A compact memory cache. Nearly the same answers, less memory.');
    expect(presetHelper(de, 'balanced', false)).toBe('Ein kompakter Gedächtnis-Cache. Fast dieselben Antworten, weniger Speicher.');
    expect(presetHelper(en, 'speed', false)).toBe('Like Balanced. The fastest.');
    expect(presetHelper(de, 'speed', false)).toBe('Wie Ausgewogen. Am schnellsten.');
    for (const id of PRESET_IDS) {
      for (const language of [en, de] as const) {
        expect(presetHelper(language, id, null), `${language.language} ${id}`).toBe(presetHelper(language, id, false));
      }
    }
  });
});

describe('a row that states none of it', () => {
  it('has no preset and says so, in both worlds of the file', () => {
    for (const mtpHead of [true, false, null] as const) {
      const plain = preview();
      expect(presetOf(plain, mtpHead), String(mtpHead)).toBeNull();
      expect(presetsUnset(plain, mtpHead), String(mtpHead)).toBe(true);
    }
    const custom = preview('aster-35b-a3b', [{ field: KNOB.kvK, value: 'q4_0' }]);
    expect(presetsUnset(custom, true)).toBe(false);
    expect(presetsUnset(custom, false)).toBe(false);
  });
});
