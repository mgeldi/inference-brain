import { renderToStaticMarkup } from 'react-dom/server';
import { beforeAll, describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import type { ModelRow } from '../../../api';
import type { ContextReach, KnobEdit, ProfilePreview } from '../../../api/preview';
import { dividerAt } from '../../../components/ui/Slider';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { createI18n, type I18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { ContextControl } from '../ContextControl';
import { ANCHORS, LADDER, LONG_LADDER, TOKENS_PER_K, holdsOf, stopsFor } from '../context';
import { fitsUpTo } from '../costs';
import { KNOB } from '../knobs';
import { needOf, railOf } from '../rail';
import { ceilingWith, extensionOf, reachOf, withoutExtension } from '../reach';
import { reachWords } from '../reachWords';
import { shownOf } from '../shown';
import { NOTHING_STAGED } from '../staging';
import type { ModelDetail } from '../useModelDetail';
import { kText } from '../words';
import { offered, previewOf, reachOffered, ropeOf, stating, withReach } from './reachFixtures';

// The Memory slider past 256K, drawn: the stops under each kind of ceiling, the words per basis in
// both languages, the mark and the badge, the one sentence where the slider simply ends, and the
// panel's figures at 512K and 1M.

const K = TOKENS_PER_K;
const noop = (): void => undefined;
const en = createI18n('en');
const de = createI18n('de');

let base: ModelRow;
beforeAll(async () => {
  const row = (await loadScenario('ready')).dashboard?.models.models[0];
  if (row === undefined) throw new Error('the ready scenario has no row');
  base = row;
});

interface Draw {
  readonly preview: ProfilePreview;
  /** The memory shown, in tokens per slot. */
  readonly memory: number;
  /** `false`: the setup wizard's page, which offers no extension. */
  readonly extension?: boolean;
  /** The shown launch runs extended (`max_context` widened). */
  readonly extended?: boolean;
  readonly edits?: readonly KnobEdit[];
}

function detailOf({ preview, memory, extension = true, extended = false, edits = [] }: Draw): ModelDetail {
  const offerBase = extension ? preview : withoutExtension(preview);
  const offer = extensionOf(offerBase);
  const staged = { ...NOTHING_STAGED, context: memory };
  const shown = shownOf({ row: base, baseline: preview, gated: preview, reading: preview, staged, launchMemory: null, mtpHead: null, ceiling: ceilingWith(preview, offer), offered: offer?.stops.map((stop) => stop.tokens) ?? [] });
  return {
    row: base,
    runningContext: null,
    ...shown,
    reach: reachOf(preview),
    extension: offer,
    extended,
    followers: [],
    memoryNote: null,
    baseline: preview,
    shown: preview,
    rail: null,
    edits,
    staged,
    apply: { busy: false },
    setContextIndex: noop,
    commitContext: noop,
  } as unknown as ModelDetail;
}

function draw(detail: ModelDetail, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <TooltipProvider>
        <ContextControl detail={detail} />
      </TooltipProvider>
    </I18nProvider>,
  );
}

const strata = (reach: ContextReach | null, memory = 256 * K, ceiling = memory): ProfilePreview => withReach(previewOf('strata'), reach, memory, ceiling);
const unlisted: ContextReach = { trained_tokens: 262_144, row: 'none', family: null, extension: null };
const native: ContextReach = { trained_tokens: 1_048_576, row: 'none', family: { id: 'glm-5.3-flash', label: 'GLM 5.3 Flash', extends: false }, extension: null };

describe('the stops of the slider under each ceiling', () => {
  it('end at 40K for a model that states 40K, and take no long stop', () => {
    const stops = stopsFor([32 * K], 40 * K);
    expect(stops.at(-1)).toBe(40 * K);
    expect(stops.filter((stop) => stop > 40 * K)).toEqual([]);
  });

  it('end at 256K for a model that states 256K, whether the file says more or not', () => {
    expect(stopsFor([], 256 * K)).toEqual(LADDER);
    expect(stopsFor([], null)).toEqual(LADDER);
  });

  it('go on to 512K and 1M under a ceiling that reaches them, without marking anything', () => {
    expect(stopsFor([], 1024 * K)).toEqual([...LADDER, ...LONG_LADDER]);
    expect(stopsFor([], 768 * K)).toEqual([...LADDER, 512 * K, 768 * K]);
  });

  it('take the stops of the extension as the library gives them, with the trained length as the ceiling of the row', () => {
    const preview = strata(reachOffered());
    const offer = extensionOf(preview);
    if (offer === null) throw new Error('no extension');
    expect(stopsFor([256 * K], ceilingWith(preview, offer), offer.stops.map((stop) => stop.tokens))).toEqual([...LADDER, 512 * K, 1024 * K]);
    // Stops that are no power of two come as they are.
    expect(stopsFor([], 262_144, [393_216, 786_432])).toEqual([...LADDER, 393_216, 786_432]);
  });

  it('keep a memory the row has past the ceiling reachable (a row written by hand)', () => {
    expect(stopsFor([524_288], 262_144)).toContain(524_288);
  });
});

describe('what the memory holds', () => {
  it('says "several books" from 384K, and a book below it', () => {
    expect(holdsOf(256 * K)).toBe('book');
    expect(holdsOf(383 * K)).toBe('book');
    expect(holdsOf(384 * K)).toBe('books');
    expect(holdsOf(1024 * K)).toBe('books');
  });

  it('puts the bookshelf at a million, in both languages, and draws an anchor only where the slider reaches it', () => {
    expect(ANCHORS.at(-1)).toEqual({ tokens: 1024 * K, word: 'shelf' });
    const long = draw(detailOf({ preview: strata(native, 256 * K, 1024 * K), memory: 1024 * K }));
    expect(long).toContain('Bookshelf');
    expect(long).toContain('several books');
    expect(draw(detailOf({ preview: strata(native, 256 * K, 1024 * K), memory: 1024 * K }), 'de')).toContain('Bücherregal');
    expect(draw(detailOf({ preview: strata(native, 256 * K, 1024 * K), memory: 1024 * K }), 'de')).toContain('mehrere Bücher');
    // A model that ends at 40K has a chat and nothing under the stops it does not have.
    const short = draw(detailOf({ preview: withReach(previewOf('strata'), { ...unlisted, trained_tokens: 40_960 }, 32 * K, 40 * K), memory: 40 * K }));
    expect(short).toContain('Chat');
    for (const word of ['Report', 'Book', 'Bookshelf']) expect(short).not.toContain(word);
    // A model that ends at 256K has no bookshelf.
    expect(draw(detailOf({ preview: strata(unlisted), memory: 256 * K }))).not.toContain('Bookshelf');
  });
});

describe('the labels', () => {
  it('read 512K and 1M, in both languages, and never 1,024K', () => {
    for (const i18n of [en, de]) {
      expect(kText(i18n, 512 * K)).toBe('512K');
      expect(kText(i18n, 1024 * K)).toBe('1M');
    }
    const html = draw(detailOf({ preview: strata(reachOffered()), memory: 1024 * K }));
    expect(html).toContain('>1M<');
    expect(html).toContain('>512K<');
    expect(html).not.toMatch(/1[.,]024K/);
    expect(draw(detailOf({ preview: strata(reachOffered()), memory: 1024 * K }), 'de')).toContain('>1M<');
  });
});

describe('a model with an extension', () => {
  it('has the extended stops past a divider, labelled for a screen reader, and the trained range as it was', () => {
    const html = draw(detailOf({ preview: strata(reachOffered()), memory: 512 * K }));
    expect(html).toContain('data-slider-divider');
    expect(html).toContain('aria-valuetext="512K tokens, extended"');
    // The ladder of the trained range is the same stops, none marked.
    expect(html).toContain('>256K<');
    expect(dividerAt([{}, {}, { zone: 'extended' }, { zone: 'extended' }])).toBeCloseTo(1.5 / 3, 6);
    expect(dividerAt([{}, {}])).toBeNull();
    expect(dividerAt([{ zone: 'extended' }, { zone: 'extended' }])).toBeNull();
  });

  it('says nothing extra at a stop within the trained length', () => {
    const html = draw(detailOf({ preview: strata(reachOffered()), memory: 128 * K }));
    expect(html).not.toContain('YaRN');
    expect(html).not.toContain('Extended');
  });

  it('marks the memory with a badge while the shown launch is stretched, and not before', () => {
    expect(draw(detailOf({ preview: strata(reachOffered()), memory: 512 * K, extended: true }))).toContain('>Extended<');
    expect(draw(detailOf({ preview: strata(reachOffered()), memory: 512 * K, extended: true }), 'de')).toContain('>Erweitert<');
    expect(draw(detailOf({ preview: strata(reachOffered()), memory: 512 * K, extended: false }))).not.toContain('>Extended<');
  });

  it('is not offered in the setup wizard: the stops end at the trained length, and nothing is said', () => {
    const wizard = detailOf({ preview: strata(reachOffered()), memory: 256 * K, extension: false });
    expect(wizard.stops.at(-1)).toBe(256 * K);
    const html = draw(wizard);
    expect(html).not.toContain('data-slider-divider');
    expect(html).not.toContain('>512K<');
    // The model has an extension, so the page does not claim there is none.
    expect(html).not.toContain('not known to be supported');
  });

  it('does not cap a model that is itself trained for a million: the wizard’s stops go on to 1M, nothing is marked', () => {
    const wizard = detailOf({ preview: strata(native, 256 * K, 1024 * K), memory: 256 * K, extension: false });
    expect(wizard.stops.at(-1)).toBe(1024 * K);
    expect(wizard.stops).toContain(512 * K);
    expect(draw(wizard)).not.toContain('data-slider-divider');
  });

  it('names the setting that goes beside an extended memory, in both languages, when it is staged', () => {
    const window = [{ field: KNOB.residentWindow, value: '32768' }];
    const html = draw(detailOf({ preview: strata(reachOffered('engine', 'none', window)), memory: 512 * K, edits: window }));
    expect(html).toContain('Also set: 32K of the memory cache stay on the GPU, the rest goes to system memory.');
    expect(draw(detailOf({ preview: strata(reachOffered('engine', 'none', window)), memory: 512 * K, edits: window }), 'de')).toContain('Zusätzlich gesetzt: 32K des Gedächtnis-Zwischenspeichers bleiben auf der GPU, der Rest liegt im Arbeitsspeicher.');
    // Not at a memory within the trained length, and not when the Expert view set it itself.
    expect(draw(detailOf({ preview: strata(reachOffered('engine', 'none', window)), memory: 128 * K, edits: window }))).not.toContain('Also set');
  });
});

describe('who vouches for the extension, in words', () => {
  const sentence = (basis: 'maker' | 'engine' | 'measured', language: I18n, memory: number): string | null => {
    const preview = strata(reachOffered(basis));
    return reachWords(language, { reach: reachOf(preview), extension: extensionOf(preview), tokens: memory, last: 1024 * K, edits: [], expert: {} }).sentence;
  };

  it('the model’s makers, in English and German, with the trained length and the factor of the stop', () => {
    expect(sentence('maker', en, 512 * K)).toBe('Past the 256K this model was trained for. Its makers describe this extension (YaRN ×2). In very long conversations the answers can still get worse.');
    expect(sentence('maker', de, 1024 * K)).toBe('Über die 256K hinaus, für die das Modell trainiert wurde. Seine Hersteller beschreiben diese Erweiterung (YaRN-Faktor ×4). Bei sehr langen Unterhaltungen können die Antworten trotzdem schlechter werden.');
  });

  it('the engine’s makers, in English and German', () => {
    expect(sentence('engine', en, 1024 * K)).toBe('Past the 256K this model was trained for. The engine’s makers describe this extension for this model (YaRN ×4) and call it experimental. In very long conversations the answers can still get worse.');
    expect(sentence('engine', de, 512 * K)).toBe('Über die 256K hinaus, für die das Modell trainiert wurde. Die Hersteller der Engine beschreiben diese Erweiterung für dieses Modell (YaRN-Faktor ×2) und nennen sie experimentell. Bei sehr langen Unterhaltungen können die Antworten trotzdem schlechter werden.');
  });

  it('says "experimental" for the engine’s own record only, not for the model card’s or a measured run', () => {
    for (const basis of ['maker', 'measured'] as const) {
      expect(sentence(basis, en, 512 * K), basis).not.toContain('experimental');
      expect(sentence(basis, de, 512 * K), basis).not.toContain('experimentell');
    }
  });

  /** A Qwen3 file: it states 40K, the makers trained it for 32K and describe YaRN to 128K, the factor stated or worked out. */
  const qwen3 = (scaleStated: boolean): ContextReach => ({
    trained_tokens: 40 * K,
    row: 'none',
    family: { id: 'qwen3-dense', label: 'Qwen3 4B, 8B, 14B and 32B', extends: true },
    extension: {
      ...offered('maker', [], scaleStated),
      original_context: 32 * K,
      max_tokens: 128 * K,
      stops: [
        { tokens: 64 * K, scale: '2' },
        { tokens: 128 * K, scale: '4' },
      ],
    },
  });
  const qwen3Sentence = (language: I18n, memory: number, scaleStated = true): string | null => {
    const preview = withReach(previewOf('llama-cpp'), qwen3(scaleStated), 32 * K, 128 * K);
    return reachWords(language, { reach: reachOf(preview), extension: extensionOf(preview), tokens: memory, last: 128 * K, edits: [], expert: {} }).sentence;
  };

  it('names the length the makers trained for, not the length the file states (Qwen3: 32K, not 40K)', () => {
    expect(qwen3Sentence(en, 64 * K)).toBe('Past the 32K this model was trained for. Its makers describe this extension (YaRN ×2). In very long conversations the answers can still get worse.');
    expect(qwen3Sentence(de, 128 * K)).toBe('Über die 32K hinaus, für die das Modell trainiert wurde. Seine Hersteller beschreiben diese Erweiterung (YaRN-Faktor ×4). Bei sehr langen Unterhaltungen können die Antworten trotzdem schlechter werden.');
    expect(qwen3Sentence(en, 64 * K)).not.toContain('40K');
  });

  it('says a factor the source does not state is worked out here, and credits the makers with the reach only', () => {
    expect(qwen3Sentence(en, 128 * K, false)).toBe('Past the 32K this model was trained for. Its makers describe this extension (YaRN; the makers state no factor, ×4 is worked out here). In very long conversations the answers can still get worse.');
    expect(qwen3Sentence(de, 128 * K, false)).toBe('Über die 32K hinaus, für die das Modell trainiert wurde. Seine Hersteller beschreiben diese Erweiterung (YaRN; die Hersteller nennen keinen Faktor, ×4 ist hier errechnet). Bei sehr langen Unterhaltungen können die Antworten trotzdem schlechter werden.');
    for (const basis of ['engine', 'measured'] as const) {
      const preview = strata(reachOffered(basis, 'none', [], false));
      const words = reachWords(en, { reach: reachOf(preview), extension: extensionOf(preview), tokens: 1024 * K, last: 1024 * K, edits: [], expert: {} }).sentence;
      expect(words, basis).toContain('×4 is worked out here');
      expect(words, basis).not.toContain('(YaRN ×4)');
    }
  });

  it('measured on this PC class, up to the end of the extension', () => {
    expect(sentence('measured', en, 512 * K)).toBe('Past the 256K this model was trained for. Measured with this model and engine up to 1M (YaRN ×2). In very long conversations the answers can still get worse.');
    expect(sentence('measured', de, 1024 * K)).toBe('Über die 256K hinaus, für die das Modell trainiert wurde. Mit diesem Modell und dieser Engine bis 1M gemessen (YaRN-Faktor ×4). Bei sehr langen Unterhaltungen können die Antworten trotzdem schlechter werden.');
  });

  it('has the information bubble say what the extension does and where it is described, in both languages', () => {
    const preview = strata(reachOffered('engine'));
    const words = (language: I18n) => reachWords(language, { reach: reachOf(preview), extension: extensionOf(preview), tokens: 256 * K, last: 1024 * K, edits: [], expert: {} }).info;
    expect(words(en)).toEqual(['The extension also changes answers slightly in short conversations. Switching it on or off restarts the model and starts the saved conversation anew.', 'Source: https://example.org/docs/long-context']);
    expect(words(de)[0]).toBe('Die Erweiterung verändert die Antworten auch in kurzen Unterhaltungen leicht. Ein- oder Ausschalten startet das Modell neu und beginnt die gespeicherte Unterhaltung von vorn.');
    expect(words(de)[1]).toBe('Quelle: https://example.org/docs/long-context');
  });

  it('says a row extended by hand in Expert is, and that the slider changes the memory only', () => {
    const custom = stating(strata(reachOffered('engine', 'custom'), 1024 * K, 1024 * K), { 'rope.scaling': 'linear', 'rope.scale': '4' });
    const words = (language: I18n) => reachWords(language, { reach: reachOf(custom), extension: extensionOf(custom), tokens: 1024 * K, last: 1024 * K, edits: [], expert: {} }).sentence;
    expect(words(en)).toBe('Extended by hand in Expert. The slider changes the memory only.');
    expect(words(de)).toBe('Von Hand unter Experte erweitert. Der Regler ändert nur das Gedächtnis.');
  });
});

describe('a model with nothing known past its own length', () => {
  const html = (memory: number, language: 'en' | 'de' = 'en', reach: ContextReach = unlisted, ceiling = 256 * K): string =>
    draw(detailOf({ preview: strata(reach, memory, ceiling), memory }), language);

  it('says the one sentence at the last stop, in both languages, and nowhere else', () => {
    expect(html(256 * K)).toContain('A longer memory is not known to be supported for this model.');
    expect(html(256 * K, 'de')).toContain('Ein längeres Gedächtnis ist für dieses Modell nicht belegt.');
    expect(html(128 * K)).not.toContain('not known to be supported');
    expect(html(32 * K)).not.toContain('not known to be supported');
  });

  it('draws no mark and no extended stop, and ends at 256K', () => {
    const detail = detailOf({ preview: strata(unlisted), memory: 256 * K });
    expect(detail.stops.at(-1)).toBe(256 * K);
    const out = draw(detail);
    expect(out).not.toContain('data-slider-divider');
    expect(out).not.toContain('>512K<');
  });

  it('a model trained for a million has the longer slider, nothing extended, and says the sentence at its end', () => {
    const out = html(1024 * K, 'en', native, 1024 * K);
    expect(out).toContain('>512K<');
    expect(out).toContain('>1M<');
    expect(out).not.toContain('data-slider-divider');
    expect(out).not.toContain('YaRN');
    expect(out).toContain('A longer memory is not known to be supported for this model.');
    expect(html(512 * K, 'en', native, 1024 * K)).not.toContain('not known to be supported');
  });

  it('says the engine is the limit where the model’s makers document a longer reach and this engine offers none', () => {
    const engineOnly: ContextReach = { ...unlisted, family: { id: 'qwen3-dense', label: 'Qwen3 4B, 8B, 14B and 32B', extends: true } };
    expect(html(256 * K, 'en', engineOnly)).toContain('A longer memory is described for this model, but this engine does not offer it.');
    expect(html(256 * K, 'de', engineOnly)).toContain('Für dieses Modell ist ein längeres Gedächtnis beschrieben, aber diese Engine bietet es nicht an.');
    expect(html(256 * K, 'en', engineOnly)).not.toContain('not known to be supported');
    expect(html(128 * K, 'en', engineOnly)).not.toContain('does not offer it');
    // A family the table knows nothing longer of keeps the model’s own sentence.
    const nothingLonger: ContextReach = { ...unlisted, family: { id: 'edge0-145b-120b', label: 'Edge0', extends: false } };
    expect(html(256 * K, 'en', nothingLonger)).toContain('A longer memory is not known to be supported for this model.');
  });

  it('a row of the owner’s with rope words of its own does not claim that nothing longer exists', () => {
    const custom = stating(strata({ ...unlisted, row: 'custom' }, 256 * K, 256 * K), { 'rope.scaling': 'yarn', 'rope.scale': '4', 'rope.original_context': '32768' });
    expect(draw(detailOf({ preview: custom, memory: 256 * K }))).not.toContain('not known to be supported');
  });
});

describe('the panel at 512K and 1M', () => {
  /** The fixture's formula for a launch whose weights stand on the card: 21,913 MiB, 2,048 MiB, 16 KiB a token, on a 32 GiB card. */
  function resident(memory: number): ProfilePreview {
    const kv = memory / 64;
    const total = 21_913 + 2_048 + kv;
    const verdict = total > 32_768 ? ({ state: 'nofit', shortfall_mib: total - 32_768 } as const) : ({ state: 'fits', free_mib: 32_768 } as const);
    return {
      ...strata(reachOffered('maker'), memory, 1024 * K),
      estimate: { weights_mib: 21_913, kv_mib: kv, projector_mib: 0, engine_mib: 2_048, other_mib: 0, total_mib: total },
      gpu: { total_mib: 32_768, free_mib: 32_768, held_by_model_mib: 0 },
      verdict,
    };
  }
  const stops = [...LADDER, ...LONG_LADDER];

  it('marks the stops the card no longer holds, whole cache on the card, at 512K and at 1M', () => {
    // 512K is 8 GiB of cache: 32,153 MiB of 32,768 fit; 1M is 16 GiB: 40,345 MiB do not.
    expect(fitsUpTo(resident(512 * K), 512 * K, stops, 32_768)).toBe(512 * K);
    expect(fitsUpTo(resident(1024 * K), 1024 * K, stops, 32_768)).toBe(512 * K);
    expect(fitsUpTo(resident(256 * K), 256 * K, stops, 32_768)).toBe(512 * K);
  });

  it('draws the 1M stop in the card’s tone while 512K is chosen, and no stop of the zone before it', () => {
    const html = draw(detailOf({ preview: resident(512 * K), memory: 512 * K }));
    const tick = (label: string): string => new RegExp(`<span class="([^"]*)">(?:<span[^>]*></span>)?${label}</span>`).exec(html)?.[1] ?? '';
    expect(tick('1M')).toMatch(/text-mem-(offload|over)/);
    expect(tick('512K')).not.toBe('');
    expect(tick('512K')).not.toMatch(/text-mem-/);
  });

  it('marks no stop for an engine whose estimate has no total (Strata keeps the experts in system memory), whatever the size', () => {
    const pack: ProfilePreview = { ...resident(1024 * K), estimate: { weights_mib: null, kv_mib: 12_672, projector_mib: 0, engine_mib: 0, other_mib: 0, total_mib: null }, verdict: { state: 'unknown' } };
    expect(fitsUpTo(pack, 1024 * K, stops, 32_768)).toBeNull();
    const html = draw(detailOf({ preview: pack, memory: 512 * K }));
    expect(html).not.toMatch(/text-mem-(offload|over)/);
  });

  it('follows the daemon’s own fit at 1M: the window on the card, the whole cache in system memory', () => {
    // Strata at 1M, window 32768: 0.39 GiB of cache on the card, 12.4 GiB pinned in RAM.
    const fit = { verdict: 'gpu' as const, split: { weights_gpu_mib: 14_000, weights_ram_mib: 8_000 + 12_672, kv_mib: 400, projector_mib: 0, overhead_mib: 2_048 }, commit_tight: null, reserve_short: null };
    const pack: ProfilePreview = { ...resident(1024 * K), estimate: { weights_mib: null, kv_mib: 12_672, projector_mib: 0, engine_mib: 0, other_mib: 0, total_mib: null }, verdict: { state: 'unknown' }, fit };
    const plan = needOf(true, pack, base);
    expect(plan).toEqual({ cardMib: 14_000 + 400 + 2_048, ramMib: 8_000 + 12_672, verdict: 'gpu' });
    const rail = railOf(pack, { plan, card: null, ramModelMib: 0, staging: true });
    expect(rail.verdict.kind).toBe('unknown');
    expect(rail.modelMib).toBe(16_448);
    expect(rail.usedMib).toBeLessThanOrEqual(32_768);
    expect(rail.ram.modelMib).toBe(20_672);
  });
});

describe('a hand-written row that already runs extended', () => {
  it('displays at its real position, marked as extended, and is the row’s own memory (no staged change)', () => {
    const row = stating(strata(reachOffered('engine', 'managed'), 1024 * K, 1024 * K), ropeOf('4'));
    const detail = detailOf({ preview: row, memory: 1024 * K, extended: true });
    expect(detail.stops[detail.contextIndex ?? -1]).toBe(1024 * K);
    const html = draw(detail);
    expect(html).toContain('aria-valuetext="1M tokens, extended"');
    expect(html).toContain('(YaRN ×4)');
    expect(html).toContain('>Extended<');
  });

  it('keeps its own value as a stop when the library offers nothing for it (no entry): at its real place, past the ceiling of the file', () => {
    const row = stating(withReach(previewOf('strata'), unlisted, 512 * K, 262_144), {});
    const detail = detailOf({ preview: row, memory: 512 * K });
    expect(detail.stops).toContain(512 * K);
  });
});
