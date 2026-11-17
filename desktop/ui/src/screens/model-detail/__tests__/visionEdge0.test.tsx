import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { VisionOffer } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { VisionFixture } from '../../../api/fixtureVision';
import { VisionOfferSchema } from '../../../api/vision';
import { NBSP, createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { engineLabel } from '../../engines/words';
import { bytesText } from '../../models/words';
import { barOf, type BarInput } from '../bar';
import { VisionControl } from '../ChoiceControls';
import { changesOf } from '../changes';
import { NOTHING_STAGED } from '../staging';
import { visionOf, type VisionLine, type VisionState } from '../vision';
import { changeText } from '../words';
import type { ModelDetail } from '../useModelDetail';

// Edge0 reads images: its picture reader (`mmproj-BF16.gguf`) is run by a helper program beside the
// engine, on the processor, and takes no GPU memory. The row of "Understand images (Vision)" in the
// three states of its table (on, off, off with the reader to fetch), in both languages, and the
// refusal of an Edge0 install that predates the helper, which names the engine and the way out.

const BYTES = 907_543_520;
const en = createI18n('en');
const de = createI18n('de');

const HERE = { bytes: BYTES, here: true, on_demand: false, on_processor: true } as const;
const TO_FETCH = { bytes: BYTES, here: false, on_demand: false, on_processor: true } as const;
const offer = (reader: VisionOffer['reader']): VisionOffer => ({ switch: 'projector', can: true, reader });

interface Case {
  readonly name: string;
  readonly reads: boolean;
  readonly reader: VisionOffer['reader'];
  readonly line: VisionLine;
  readonly on: boolean;
  readonly size: number | null;
  readonly en: string;
  readonly de: string;
}

// The model page's words of the design, verbatim ({size} is the reader's file as the product counts it).
const TABLE: readonly Case[] = [
  {
    name: 'on',
    reads: true,
    reader: HERE,
    line: 'onProcessor',
    on: true,
    size: BYTES,
    en: 'Reads images in requests. The picture reader runs on the processor and takes no GPU memory.',
    de: 'Liest Bilder in Anfragen. Der Bildleser läuft auf dem Prozessor und braucht keinen GPU-Speicher.',
  },
  {
    name: 'off, the reader file is here',
    reads: false,
    reader: HERE,
    line: 'offProcessor',
    on: false,
    size: BYTES,
    en: 'Off. Switched on, the picture reader runs on the processor and takes no GPU memory.',
    de: 'Aus. Eingeschaltet läuft der Bildleser auf dem Prozessor und braucht keinen GPU-Speicher.',
  },
  {
    name: 'off, the reader file is to fetch',
    reads: false,
    reader: TO_FETCH,
    line: 'offFetchProcessor',
    on: false,
    size: BYTES,
    en: `Off. Switching on fetches the picture reader (865.5${NBSP}MB); it runs on the processor and takes no GPU memory.`,
    de: `Aus. Beim Einschalten wird der Bildleser geladen (865,5${NBSP}MB); er läuft auf dem Prozessor und braucht keinen GPU-Speicher.`,
  },
  {
    name: 'on, the size is not known',
    reads: true,
    reader: { bytes: null, here: true, on_demand: false, on_processor: true },
    line: 'onProcessor',
    on: true,
    size: null,
    en: 'Reads images in requests. The picture reader runs on the processor and takes no GPU memory.',
    de: 'Liest Bilder in Anfragen. Der Bildleser läuft auf dem Prozessor und braucht keinen GPU-Speicher.',
  },
  {
    name: 'off, the reader file is here, the size is not known',
    reads: false,
    reader: { bytes: null, here: true, on_demand: false, on_processor: true },
    line: 'offProcessor',
    on: false,
    size: null,
    en: 'Off. Switched on, the picture reader runs on the processor and takes no GPU memory.',
    de: 'Aus. Eingeschaltet läuft der Bildleser auf dem Prozessor und braucht keinen GPU-Speicher.',
  },
  {
    name: 'off, a reader of no known size that is not here: it is looked for',
    reads: false,
    reader: { bytes: null, here: false, on_demand: false, on_processor: true },
    line: 'offSearch',
    on: false,
    size: null,
    en: 'Off. Switching on looks for this model’s picture reader and fetches it.',
    de: 'Aus. Beim Einschalten wird der Bildleser dieses Modells gesucht und geladen.',
  },
];

/** The words a row draws, tags gone. */
function textOf(html: string): string {
  return html.replace(/<[^>]*>/g, '').replace(/&#x27;/g, "'").replace(/&amp;/g, '&');
}

function draw(vision: VisionState, language: 'en' | 'de' = 'en'): string {
  const detail = { vision, baseline: {}, apply: { busy: false }, setVision: () => undefined } as unknown as ModelDetail;
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <VisionControl detail={detail} />
    </I18nProvider>,
  );
}

describe('the images row of an Edge0 model, in each state of its table', () => {
  for (const row of TABLE) {
    it(`${row.name}: a live switch, and the line of the design in both languages`, () => {
      const state = visionOf(row.reads, offer(row.reader), null, 'edge0');
      expect(state.line).toBe(row.line);
      expect(state.hasSwitch).toBe(true);
      expect(state.on).toBe(row.on);
      expect(state.size).toBe(row.size);
      for (const [language, words] of [['en', row.en], ['de', row.de]] as const) {
        const html = draw(state, language);
        expect(textOf(html), `${row.name} ${language}`).toContain(words);
        expect(html).toContain('role="switch"');
        expect(html).toContain(`aria-checked="${String(row.on)}"`);
        expect(html).not.toMatch(/<button[^>]*role="switch"[^>]*\sdisabled=""/);
        expect(html).not.toContain('{size}');
      }
    });
  }

  it('names no figure of GPU memory in any of its lines: the reader takes none', () => {
    const memory = /MB of GPU memory|that much GPU memory|MB GPU-Speicher|so viel GPU-Speicher|extra GPU memory|zusätzlichen GPU-Speicher/;
    for (const row of TABLE) {
      for (const language of ['en', 'de'] as const) {
        const words = textOf(draw(visionOf(row.reads, offer(row.reader), null, 'edge0'), language));
        expect(words, `${row.name} ${language}`).not.toMatch(memory);
        if (row.line !== 'offSearch') expect(words, `${row.name} ${language}`).toMatch(language === 'en' ? /on the processor and takes no GPU memory/ : /auf dem Prozessor und braucht keinen GPU-Speicher/);
      }
    }
  });

  it('puts the engine of the reader before the other two kinds when a service names more than one', () => {
    const both = { bytes: BYTES, here: true, on_demand: true, on_processor: true } as const;
    expect(visionOf(true, offer(both), null).line).toBe('onProcessor');
    expect(visionOf(false, offer(both), null).line).toBe('offProcessor');
    expect(visionOf(false, offer({ ...both, here: false }), null).line).toBe('offFetchProcessor');
  });

  it('is the line of a reader on a card for the engines whose reader stands there, and of one on demand for Strata', () => {
    expect(visionOf(true, offer({ bytes: BYTES, here: true, on_demand: false, on_processor: false }), null).line).toBe('on');
    expect(visionOf(true, offer({ bytes: BYTES, here: true, on_demand: true, on_processor: false }), null).line).toBe('onDemand');
  });
});

describe('the staged switch of an Edge0 row', () => {
  it('fetches the reader file only for an on that has one to fetch, and shows the line of what is staged', () => {
    const coming = visionOf(false, offer(TO_FETCH), true, 'edge0');
    expect(coming).toMatchObject({ on: true, reads: false, line: 'onProcessor', fetch: BYTES, looks: false, reader: BYTES });
    const here = visionOf(false, offer(HERE), true, 'edge0');
    expect(here).toMatchObject({ on: true, line: 'onProcessor', fetch: null, looks: false });
    // Off again, or an off that was saved, fetches nothing.
    expect(visionOf(true, offer(HERE), false, 'edge0')).toMatchObject({ on: false, reads: true, line: 'offProcessor', fetch: null });
    expect(visionOf(true, offer(TO_FETCH), false, 'edge0').fetch).toBeNull();
  });

  it('lists the change in the bar with what it fetches, and with nothing when the reader is here', () => {
    const detail = (vision: VisionState) =>
      changesOf(en, { edits: [], staged: { ...NOTHING_STAGED, vision: true }, baseline: null, identity: { name: null, alias: null }, vision } as unknown as Parameters<typeof changesOf>[1]).map((change) => changeText(en, change));
    expect(detail(visionOf(false, offer(TO_FETCH), true, 'edge0'))).toEqual([`Images on · fetches 865.5${NBSP}MB`]);
    expect(detail(visionOf(false, offer(HERE), true, 'edge0'))).toEqual(['Images on']);
  });

  it('counts the size of the reader the estimate is asked for, and the library puts nothing of it on the card (`reader` is the file’s size)', () => {
    expect(visionOf(false, offer(TO_FETCH), true, 'edge0').reader).toBe(BYTES);
    expect(visionOf(false, offer(TO_FETCH), false, 'edge0').reader).toBe(BYTES);
  });
});

describe('an Edge0 row the service lists no offer for', () => {
  it('has a live switch whose line says the reader runs on the processor, never that it takes GPU memory', () => {
    expect(visionOf(false, null, null, 'edge0')).toMatchObject({ hasSwitch: true, on: false, reads: false, line: 'offProcessor', looks: false });
    expect(visionOf(true, null, null, 'edge0')).toMatchObject({ hasSwitch: true, on: true, reads: true, line: 'onProcessor' });
    expect(visionOf(false, null, true, 'edge0')).toMatchObject({ hasSwitch: true, on: true, line: 'onProcessor', looks: true });
    for (const language of ['en', 'de'] as const) {
      const words = textOf(draw(visionOf(false, null, null, 'edge0'), language));
      expect(words).not.toMatch(/extra GPU memory|zusätzlichen GPU-Speicher/);
      expect(words).toMatch(language === 'en' ? /on the processor and takes no GPU memory/ : /auf dem Prozessor und braucht keinen GPU-Speicher/);
    }
  });

  it('claims nothing where the launch does not resolve either: no switch, and the engine does not say', () => {
    expect(visionOf(null, null, null, 'edge0')).toMatchObject({ hasSwitch: false, line: 'unknown' });
  });

  it('does not touch the engines whose reader does not run on the processor', () => {
    expect(visionOf(false, null, null, 'llama-cpp').line).toBe('description');
    expect(visionOf(false, null, null, 'strata').line).toBe('description');
    expect(visionOf(false, null, null, 'polystrata')).toMatchObject({ hasSwitch: false, line: 'engineNone' });
  });
});

describe('what the service writes of a reader that runs on the processor', () => {
  const wire = { switch: 'projector', can: true };

  it('reads `on_processor`, and its absence as a reader that does not', () => {
    expect(VisionOfferSchema.parse({ ...wire, reader: { bytes: BYTES, here: false, on_demand: false, on_processor: true } }).reader).toEqual(TO_FETCH);
    expect(VisionOfferSchema.parse({ ...wire, reader: { bytes: BYTES, here: true } }).reader).toEqual({ bytes: BYTES, here: true, on_demand: false, on_processor: false });
    expect(VisionOfferSchema.parse({ ...wire, reader: { bytes: null, here: true, on_processor: null } }).reader?.on_processor).toBe(false);
  });

  it('reads the offer of Edge0 as the engine word that switches it by a reader file', () => {
    expect(VisionOfferSchema.parse({ switch: 'projector', can: true, reader: { bytes: BYTES, here: true, on_demand: false, on_processor: true } })).toMatchObject({ switch: 'projector' });
  });
});

describe('the refusal of an Edge0 install that has no picture reader program', () => {
  const BAR: BarInput = {
    running: false,
    changes: [{ kind: 'vision', from: null, to: '', preset: null, thinking: null, vision: true, fetch: `865.5${NBSP}MB` }],
    nofit: false,
    phase: { kind: 'vision-failed', failure: 'vision_encoder_missing', applied: false },
    restart: { kind: 'next-start' },
    savesConversation: true,
    engine: 'Edge0',
  };

  it('names the engine and the way out, in both languages, with no file to choose', () => {
    expect(barOf(en, BAR)).toMatchObject({
      tone: 'failed',
      rest: 'This Edge0 install has no picture reader program (strata-vision). Reinstall Edge0 under Engines, then switch images on.',
      chooseFile: false,
      openLogs: false,
      canApply: true,
    });
    expect(barOf(de, BAR)).toMatchObject({
      rest: 'Dieser Edge0-Installation fehlt das Bildleser-Programm (strata-vision). Edge0 unter Engines neu installieren, dann Bilder einschalten.',
      chooseFile: false,
      openLogs: false,
    });
  });

  it('names Strata for a Strata row, from the same words', () => {
    expect(barOf(en, { ...BAR, engine: 'Strata' }).rest).toBe('This Strata install has no picture reader program (strata-vision). Reinstall Strata under Engines, then switch images on.');
    expect(barOf(de, { ...BAR, engine: 'Strata' }).rest).toBe('Dieser Strata-Installation fehlt das Bildleser-Programm (strata-vision). Strata unter Engines neu installieren, dann Bilder einschalten.');
  });

  it('says what was applied when only the switch was refused, and leaves no placeholder standing', () => {
    const partly = barOf(en, { ...BAR, phase: { kind: 'vision-failed', failure: 'vision_encoder_missing', applied: true } });
    expect(partly.rest).toBe('The other changes are applied; images were not switched. This Edge0 install has no picture reader program (strata-vision). Reinstall Edge0 under Engines, then switch images on.');
    for (const language of [en, de]) {
      expect(barOf(language, BAR).rest).not.toContain('{engine}');
      expect(barOf(language, { ...BAR, phase: { kind: 'vision-failed', failure: 'no_projector_found', applied: false } }).rest).not.toContain('{engine}');
    }
  });

  it('takes the engine’s name from the row’s kind, as the Engines screen names it', () => {
    expect(engineLabel(en, 'edge0')).toBe('Edge0');
    expect(engineLabel(de, 'edge0')).toBe('Edge0');
    expect(engineLabel(en, 'strata')).toBe('Strata');
    expect(engineLabel(en, 'llama-cpp')).toBe('llama.cpp');
  });
});

describe('the sample data of the three Edge0 states', () => {
  async function offers(search: string, key: string): Promise<{ readonly reads: boolean | null; readonly offer: VisionOffer | null }> {
    const ready = await loadScenario('ready');
    if (ready.dashboard === null) throw new Error('the ready scenario has no dashboard');
    const fixture = new VisionFixture(search);
    const dashboard = fixture.rows(ready.dashboard, key);
    const row = dashboard.models.models.find((candidate) => candidate.key === key);
    const product = fixture.catalog(ready.product, dashboard.models.models, key);
    return { reads: row?.vision ?? null, offer: product.catalog.models.find((candidate) => candidate.key === key)?.vision ?? null };
  }

  it('has an Edge0 row with images on, one with them off, and one whose reader file is to fetch', async () => {
    const on = await offers('?vision=on-processor', 'aster-35b-a3b');
    expect(on.reads).toBe(true);
    expect(visionOf(on.reads, on.offer, null, 'edge0')).toMatchObject({ line: 'onProcessor', hasSwitch: true, on: true });
    const off = await offers('?vision=off-processor', 'aster-35b-a3b');
    expect(visionOf(off.reads, off.offer, null, 'edge0')).toMatchObject({ line: 'offProcessor', on: false });
    const fetch = await offers('?vision=fetch-processor', 'aster-35b-a3b');
    expect(visionOf(fetch.reads, fetch.offer, null, 'edge0')).toMatchObject({ line: 'offFetchProcessor', on: false, fetch: null });
    expect(visionOf(fetch.reads, fetch.offer, true, 'edge0')).toMatchObject({ fetch: BYTES });
  });

  it('has an Edge0 row of the install without the helper program, whose reader is still to fetch', async () => {
    const old = await offers('?vision=old-processor', 'aster-35b-a3b');
    expect(visionOf(old.reads, old.offer, null, 'edge0')).toMatchObject({ line: 'offFetchProcessor', hasSwitch: true, on: false });
  });
});

describe('the sizes of the reader as the product counts a file', () => {
  it('say 865.5 MB for the reader file of the released folders', () => {
    expect(bytesText(907_543_008, en)).toBe(`865.5${NBSP}MB`);
    expect(bytesText(907_543_008, de)).toBe(`865,5${NBSP}MB`);
  });
});
