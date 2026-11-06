import { describe, expect, it } from 'vitest';

import { CAUTION_CODES, EngineRankingSchema, MEASURED_CODES, STRENGTH_CODES, type Reason } from '../../../api/ranking';
import rankingWire from '../../../api/wire/ranking.json';
import { createI18n } from '../../../i18n';
import type { EngineCard } from '../engines';
import { backendName, becauseWords, cardDescription, cardName, cardNotes, noteWords, reasonWords, routeWords, whyWords } from '../engineWords';

// R2-1: the library's codes become short words, in both languages, with no placeholder left open.

function reason(code: Reason['code'], change: Partial<Reason> = {}): Reason {
  return { code, build: '', tokensPerSecond: null, fastest: '', buildDiffers: false, ...change };
}

const REASONS: readonly Reason[] = [
  ...MEASURED_CODES.map((code) => reason(code, { build: 'b12000', tokensPerSecond: 130.5, fastest: 'llama-cpp' })),
  ...STRENGTH_CODES.map((code) => reason(code)),
  ...CAUTION_CODES.map((code) => reason(code)),
];

describe('the reasons behind an engine\'s place', () => {
  it('have words in English and German for every code, with no open placeholder', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    expect(REASONS).toHaveLength(MEASURED_CODES.length + STRENGTH_CODES.length + CAUTION_CODES.length);
    for (const entry of REASONS) {
      const english = reasonWords(en, entry);
      const german = reasonWords(de, entry);
      expect(english, entry.code).not.toBeNull();
      expect(german, entry.code).not.toBeNull();
      expect(english, entry.code).not.toMatch(/\{\w+\}/);
      expect(german, entry.code).not.toMatch(/\{\w+\}/);
      expect(german, entry.code).not.toBe(english);
    }
  });

  it('say the figure, the build and the name of the faster engine of a measurement, in the language\'s number format', () => {
    const fastest = reason('measured_fastest', { build: 'b12000', tokensPerSecond: 130, fastest: '' });
    const slower = reason('measured_slower', { build: '0.1.43', tokensPerSecond: 61.2, fastest: 'llama-cpp' });
    // A whole rate has no fraction digit ("130", not "130.0"), a fractional one has one.
    expect(reasonWords(createI18n('en'), fastest)).toBe('Fastest in a measurement: 130 tokens per second (version b12000)');
    expect(reasonWords(createI18n('de'), fastest)).toBe('In einer Messung am schnellsten: 130 Token pro Sekunde (Version b12000)');
    expect(reasonWords(createI18n('en'), slower)).toBe('In a measurement slower than llama.cpp: 61.2 tokens per second (version 0.1.43)');
    expect(reasonWords(createI18n('de'), slower)).toContain('langsamer als llama.cpp: 61,2 Token pro Sekunde');
  });

  it('name an engine by its name, never by its backend kind', () => {
    const en = createI18n('en');
    expect(backendName(en, 'llama-cpp')).toBe('llama.cpp');
    expect(backendName(en, 'polystrata')).toBe('PolyStrata');
    expect(backendName(en, 'strata')).toBe('Strata');
    expect(backendName(en, 'future-engine')).toBe('future-engine');
    expect(reasonWords(en, reason('measured_slower', { build: 'b1', tokensPerSecond: 5, fastest: 'freetoken' }))).toContain('slower than FreeToken');
  });

  it('leave out a code this build does not know', () => {
    const unknown = reason('unknown');
    expect(reasonWords(createI18n('en'), unknown)).toBeNull();
    expect(whyWords(createI18n('en'), [unknown, ...REASONS.slice(-1)])).toHaveLength(1);
  });

  it('keep caveats out of the reasons: the cautions are the note line, with the word that a measurement used another version', () => {
    const en = createI18n('en');
    const { engines } = EngineRankingSchema.parse(rankingWire.nvidia_linux);
    const strata = engines.find((engine) => engine.backend === 'strata');
    if (strata === undefined) throw new Error('strata is ranked');
    expect(whyWords(en, strata.reasons).join(' ')).not.toMatch(/prepared|own format|needs/i);
    expect(noteWords(en, strata)).toEqual(['Needs a prepared model, not just the file']);
    const differs = { reasons: [reason('measured_fastest', { build: 'b12000', tokensPerSecond: 130, buildDiffers: true })], cautions: [] };
    expect(noteWords(en, differs)).toEqual(['The measurement used another version of the engine than the one used here']);
    expect(noteWords(createI18n('de'), differs)).toEqual(['Die Messung nutzte eine andere Version der Engine als die hier verwendete']);
  });

  it('keep the word that a measurement used another version for an engine that is there, and drop its set-up cautions', () => {
    const en = createI18n('en');
    const reasons = [reason('measured_fastest', { build: 'b12000', tokensPerSecond: 130, buildDiffers: true })];
    const cautions = [reason('prepared_models')];
    const installed = { version: 'b6871' } as EngineCard['installed'];
    expect(cardNotes(en, { reasons, cautions, installed: null })).toEqual([
      'Needs a prepared model, not just the file',
      'The measurement used another version of the engine than the one used here',
    ]);
    expect(cardNotes(en, { reasons, cautions, installed })).toEqual(['The measurement used another version of the engine than the one used here']);
    expect(cardNotes(en, { reasons: [reason('measured_fastest', { build: 'b6871', tokensPerSecond: 130 })], cautions, installed })).toEqual([]);
  });

  it('address nobody: no "you" in English and no "du" or "Sie" in German', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    for (const entry of REASONS) {
      expect(reasonWords(en, entry), entry.code).not.toMatch(/\byou(r)?\b/i);
      expect(reasonWords(de, entry), entry.code).not.toMatch(/\b(du|dein\w*|Sie|Ihr\w*)\b/);
    }
  });

  it('keep the jargon of the old copy out: no "expert models", no "on <build>", no "build" for a version', () => {
    for (const language of ['en', 'de'] as const) {
      const i18n = createI18n(language);
      for (const entry of REASONS) {
        const words = reasonWords(i18n, entry) ?? '';
        expect(words, `${language} ${entry.code}`).not.toMatch(/expert models|Expertenmodell|\bbuild\b|\bBuild\b/);
      }
    }
  });
});

describe('the route and the reason an engine is not available', () => {
  it('words each route that can be used, and nothing for one that cannot', () => {
    const en = createI18n('en');
    expect(routeWords(en, { kind: 'automatic' }, 'llama.cpp')).toBe('Installs automatically');
    expect(routeWords(en, { kind: 'guided', layer: 'WSL2' }, 'vLLM')).toContain('WSL2');
    expect(routeWords(en, { kind: 'unavailable', because: 'platform' }, 'NInfer')).toBeNull();
    expect(routeWords(createI18n('de'), { kind: 'guided', layer: 'WSL2' }, 'vLLM')).toContain('Geführte Einrichtung');
  });

  it('says plainly that an engine the person has is needed, and that Inference Brain cannot install it yet', () => {
    expect(routeWords(createI18n('en'), { kind: 'adopt' }, 'Strata')).toBe('Only if Strata is already on this PC. Inference Brain cannot install it yet.');
    expect(routeWords(createI18n('de'), { kind: 'adopt' }, 'Strata')).toBe('Nur wenn Strata schon auf diesem PC ist. Inference Brain kann es noch nicht selbst installieren.');
  });

  it('names the makers whose card an engine needs, and says so when any card will do', () => {
    const en = createI18n('en');
    expect(becauseWords(en, { kind: 'unavailable', because: 'needs_gpu', vendors: ['nvidia'] })).toBe('it needs a graphics card from NVIDIA.');
    expect(becauseWords(en, { kind: 'unavailable', because: 'needs_gpu', vendors: ['nvidia', 'amd'] })).toBe('it needs a graphics card from NVIDIA or AMD.');
    expect(becauseWords(en, { kind: 'unavailable', because: 'needs_gpu', vendors: [] })).toBe('it needs a graphics card.');
    expect(becauseWords(en, { kind: 'unavailable', because: 'platform' })).toContain('this system');
    expect(becauseWords(createI18n('de'), { kind: 'unavailable', because: 'needs_gpu', vendors: ['nvidia'] })).toBe('braucht eine Grafikkarte von NVIDIA.');
  });
});

describe('the names and descriptions of the cards', () => {
  it('give every engine of the ranking a name and a description in both languages', () => {
    const { engines } = EngineRankingSchema.parse(rankingWire.nvidia_linux);
    const family = (backend: string) => (backend === 'llama-cpp' ? 'llama' : backend === 'polystrata' ? 'strata' : backend) as 'llama' | 'strata' | 'ninfer' | 'vllm' | 'freetoken';
    for (const language of ['en', 'de'] as const) {
      const i18n = createI18n(language);
      for (const engine of engines) {
        const entry = { backend: engine.backend, family: family(engine.backend) };
        expect(cardName(i18n, entry), engine.backend).not.toBe('');
        expect(cardDescription(i18n, entry), engine.backend).not.toMatch(/^wizard\./);
      }
    }
    expect(cardName(createI18n('en'), { backend: 'polystrata', family: 'strata' })).toBe('PolyStrata');
    expect(cardName(createI18n('en'), { backend: 'strata', family: 'strata' })).toBe('Strata');
  });
});
