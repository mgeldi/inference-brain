import { renderToStaticMarkup } from 'react-dom/server';
import { MemoryRouter } from 'react-router';
import { beforeEach, describe, expect, it } from 'vitest';

import type { ModelRow } from '../../../api';
import { loadScenario, type Scenario } from '../../../api/fixtureData';
import { MAX_CONTEXT, modelPreview } from '../../../api/fixtureModelDetail';
import type { KnobEdit, ProfilePreview } from '../../../api/preview';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { fieldsFor } from '../apply';
import { MemoryRow } from '../expert/MemoryRow';
import { shownOf } from '../shown';
import { editsOf, isStaged, NOTHING_STAGED, type Staged } from '../staging';
import { CATALOG_MAX_TOKENS, ceilingOf, checkExact, exactEntryOf, type ExactEntry } from '../exact';
import { KNOB } from '../knobs';
import type { ModelDetail } from '../useModelDetail';

// The exact memory size of the Expert view (UI4): which text is a size, how large a size may be,
// what the field shows and says, and that a typed size goes the way a slider stop goes.

const KEY = 'halo-e4b';
const noop = (): void => undefined;

let ready: Scenario;

beforeEach(async () => {
  ready = await loadScenario('ready');
});

function rowOf(key: string): ModelRow {
  const found = ready.dashboard?.models.models.find((candidate) => candidate.key === key);
  if (found === undefined) throw new Error(`no row ${key}`);
  return found;
}

function previewOf(key: string, edits: readonly KnobEdit[] = []): ProfilePreview {
  if (ready.preview === null || ready.dashboard === null) throw new Error('no preview');
  return modelPreview(ready.preview, { modelKey: key, edits, product: ready.product, dashboard: ready.dashboard, search: '' });
}

describe('checkExact', () => {
  const max = 65_536;

  it('takes any positive whole number up to the most, in any form digits come in', () => {
    expect(checkExact('1', max)).toEqual({ kind: 'ok', tokens: 1 });
    expect(checkExact('4096', max)).toEqual({ kind: 'ok', tokens: 4096 });
    expect(checkExact('65536', max)).toEqual({ kind: 'ok', tokens: 65_536 });
    expect(checkExact('  32768 ', max)).toEqual({ kind: 'ok', tokens: 32_768 });
    expect(checkExact('0032768', max)).toEqual({ kind: 'ok', tokens: 32_768 });
    // The group of thousands a German or a French reader writes: a plain, a no-break and a thin space.
    expect(checkExact('32 768', max)).toEqual({ kind: 'ok', tokens: 32_768 });
    expect(checkExact('32\u00a0768', max)).toEqual({ kind: 'ok', tokens: 32_768 });
    expect(checkExact('32\u202f768', max)).toEqual({ kind: 'ok', tokens: 32_768 });
  });

  it('names what is wrong with the rest, and saves none of it', () => {
    expect(checkExact('', max)).toEqual({ kind: 'empty' });
    expect(checkExact('   ', max)).toEqual({ kind: 'empty' });
    expect(checkExact('0', max)).toEqual({ kind: 'zero' });
    expect(checkExact('000', max)).toEqual({ kind: 'zero' });
    for (const text of ['-5', '+5', '1.5', '1,5', '131072.0', '1e5', '0x10', 'abc', '12k', '１２']) {
      expect(checkExact(text, max), text).toEqual({ kind: 'whole' });
    }
    expect(checkExact('65537', max)).toEqual({ kind: 'above', max });
    expect(checkExact('99999999999999999999999', max)).toEqual({ kind: 'above', max });
  });

  it('holds the same line at the catalog bound', () => {
    expect(checkExact(String(CATALOG_MAX_TOKENS), CATALOG_MAX_TOKENS)).toEqual({ kind: 'ok', tokens: CATALOG_MAX_TOKENS });
    expect(checkExact(String(CATALOG_MAX_TOKENS + 1), CATALOG_MAX_TOKENS)).toEqual({ kind: 'above', max: CATALOG_MAX_TOKENS });
  });
});

describe('ceilingOf', () => {
  it('is the model file’s ceiling when the preview states one, else what the catalog holds', () => {
    expect(ceilingOf(65_536, 1)).toBe(65_536);
    expect(ceilingOf(null, 1)).toBe(CATALOG_MAX_TOKENS);
    expect(ceilingOf(0, 1)).toBe(CATALOG_MAX_TOKENS);
  });

  it('keeps the total over the slots within the catalog, whatever the model says', () => {
    expect(ceilingOf(null, 4)).toBe(Math.floor(CATALOG_MAX_TOKENS / 4));
    expect(ceilingOf(CATALOG_MAX_TOKENS, 4)).toBe(Math.floor(CATALOG_MAX_TOKENS / 4));
    expect(ceilingOf(65_536, 4)).toBe(65_536);
    expect(ceilingOf(null, 0)).toBe(CATALOG_MAX_TOKENS);
  });

  it('is read from the preview of the fixture model that states a ceiling, and from none that does not', () => {
    expect(previewOf(KEY).max_context).toEqual({ tokens: MAX_CONTEXT[KEY], widened_by_rope_scaling: false });
    expect(previewOf('aster-35b-a3b').max_context).toBeNull();
  });
});

describe('exactEntryOf', () => {
  const base = { shown: 32_768, max: 65_536, known: true };

  it('shows the memory of the page while nothing is typed, and nothing for a row with none', () => {
    expect(exactEntryOf({ ...base, draft: null })).toMatchObject({ text: '32768', problem: null, open: false, pending: null });
    expect(exactEntryOf({ ...base, draft: null, shown: null })).toMatchObject({ text: '', open: false });
  });

  it('keeps what is typed, and is open until the page has taken it over', () => {
    expect(exactEntryOf({ ...base, draft: '40000' })).toMatchObject({ text: '40000', problem: null, open: true, pending: 40_000 });
    expect(exactEntryOf({ ...base, draft: '70000' })).toMatchObject({ text: '70000', problem: { kind: 'above', max: 65_536 }, open: true, pending: null });
    expect(exactEntryOf({ ...base, draft: '' })).toMatchObject({ problem: { kind: 'empty' }, open: true, pending: null });
  });
});

describe('a typed size is staged as a slider stop is', () => {
  it('is an edit of the same field, so that the estimate is asked for it', () => {
    const saved = previewOf(KEY);
    const staged: Staged = { ...NOTHING_STAGED, context: 40_000 };
    expect(editsOf(staged, saved, null)).toEqual([{ field: KNOB.context, value: '40000' }]);
    expect(editsOf({ ...NOTHING_STAGED, context: 32_768 }, saved, null)).toEqual([]);
    // The estimate follows the size: the page's memory is kept on the GPU at the rate of the cache.
    expect(previewOf(KEY, [{ field: KNOB.context, value: '40000' }]).estimate.kv_mib).toBeGreaterThan(previewOf(KEY).estimate.kv_mib ?? 0);
  });

  it('puts the size on the slider as a stop of its own, and the slider and the field agree', () => {
    const row = rowOf(KEY);
    const saved = previewOf(KEY);
    const state = shownOf({ row, baseline: saved, gated: saved, reading: saved, staged: { ...NOTHING_STAGED, context: 40_000 }, launchMemory: null, mtpHead: null });
    expect(state.shownContext).toBe(40_000);
    expect(state.stops[state.contextIndex ?? -1]).toBe(40_000);
    expect(state.stops).toContain(32_768);
    expect(exactEntryOf({ draft: null, shown: state.shownContext, max: 65_536, known: true }).text).toBe('40000');
  });

  it('is written where the row keeps its memory, like any stop', () => {
    const row = rowOf(KEY);
    const catalog = { fields: {}, context: 32_768 };
    const edits: readonly KnobEdit[] = [{ field: KNOB.context, value: '40000' }];
    expect(fieldsFor({ row, catalog, edits, lift: null })).toEqual({ context: 40_000 * (row.slot_policy === 'split_evenly' ? (row.effective_slots ?? 1) : 1) });
  });

  it('is a staged change while it is being typed, so that a discard has something to take back', () => {
    expect(isStaged(NOTHING_STAGED)).toBe(false);
    expect(isStaged({ ...NOTHING_STAGED, contextText: '4' })).toBe(true);
  });
});

// --- drawing -------------------------------------------------------------------------------------

function entryOf(draft: string | null, shown: number | null = 32_768, known = true): ExactEntry {
  return exactEntryOf({ draft, shown, max: 65_536, known });
}

function detailOf(entry: ExactEntry, gate: ModelDetail['contextAvailability'] = { kind: 'editable' }): ModelDetail {
  return {
    row: rowOf(KEY),
    contextAvailability: gate,
    apply: { busy: false },
    exact: entry,
    typeContext: noop,
    settleContext: noop,
  } as unknown as ModelDetail;
}

function draw(node: React.ReactNode, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <MemoryRouter>
      <I18nProvider language={language}>{node}</I18nProvider>
    </MemoryRouter>,
  );
}

describe('the exact size row of the Expert view', () => {
  it('has the field under the label “Exact size (tokens)”, with the memory of the page in it', () => {
    const english = draw(<MemoryRow detail={detailOf(entryOf(null))} />);
    expect(english).toContain('>Memory<');
    expect(english).toContain('Exact size (tokens)');
    expect(english).toContain('value="32768"');
    expect(english).toContain('Any whole number up to 65,536.');
    expect(english).not.toContain('aria-invalid="true"');
  });

  it('says in German what it is and how far it goes', () => {
    const german = draw(<MemoryRow detail={detailOf(entryOf(null))} />, 'de');
    expect(german).toContain('>Gedächtnis<');
    expect(german).toContain('Genaue Größe (Tokens)');
    expect(german).toContain('Beliebige ganze Zahl bis 65.536.');
  });

  it('says what is wrong under the field, in both languages, and marks the field', () => {
    const cases: readonly [string, string, string][] = [
      ['abc', 'Not a whole number. Digits only, for example 131072.', 'Keine ganze Zahl. Nur Ziffern, zum Beispiel 131072.'],
      ['0', 'Zero is not a size. Enter 1 or more.', 'Null ist keine Größe. Mindestens 1 eintragen.'],
      ['70000', 'More than the model reads: 65,536 tokens at most.', 'Mehr, als das Modell liest: höchstens 65.536 Tokens.'],
    ];
    for (const [text, english, german] of cases) {
      const html = draw(<MemoryRow detail={detailOf(entryOf(text))} />);
      expect(html, text).toContain(english);
      expect(html, text).toContain('aria-invalid="true"');
      expect(html, text).toContain(`value="${text}"`);
      expect(draw(<MemoryRow detail={detailOf(entryOf(text))} />, 'de'), text).toContain(german);
    }
  });

  it('says nothing yet of an empty field, and does not mark it', () => {
    const html = draw(<MemoryRow detail={detailOf(entryOf(''))} />);
    expect(html).not.toContain('aria-invalid="true"');
    expect(html).not.toContain('Not a whole number');
  });

  it('speaks of the catalog’s bound where the model file states none', () => {
    const html = draw(<MemoryRow detail={detailOf(exactEntryOf({ draft: '5000000000', shown: 32_768, max: CATALOG_MAX_TOKENS, known: false }))} />);
    expect(html).toContain('Too large: 4,294,967,295 tokens at most.');
    expect(draw(<MemoryRow detail={detailOf(entryOf(null, 32_768, false))} />)).toContain('Any whole number.');
  });

  it('is held like the slider: a raw argument that states the memory, a lock of the library and an engine with no memory setting leave no field', () => {
    const raw = draw(<MemoryRow detail={detailOf(entryOf(null), { kind: 'raw', arg: '--ctx-size' })} />);
    expect(raw).not.toContain('inputMode');
    expect(raw).toContain('Set by raw argument');
    expect(raw).toContain('--ctx-size');
    const locked = draw(<MemoryRow detail={detailOf(entryOf(null), { kind: 'locked', reason: 'the engine fixes it' })} />);
    expect(locked).not.toContain('inputMode');
    expect(locked).toContain('the engine fixes it');
    const absent = draw(<MemoryRow detail={detailOf(entryOf(null), { kind: 'absent' })} />);
    expect(absent).not.toContain('inputMode');
    expect(absent).toContain('This engine has no such setting.');
  });

  it('has a German twin for every sentence it can say', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    for (const key of ['modelDetail.exact.label', 'modelDetail.exact.hint', 'modelDetail.exact.zero', 'modelDetail.exact.whole', 'modelExpert.memory.hint'] as const) {
      expect(en.t(key)).not.toBe('');
      expect(de.t(key)).not.toBe(en.t(key));
    }
  });
});
