import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { fixturePairs, withPairs } from '../../../api/fixturePairs';
import type { Pair, PairVision } from '../../../api/pairs';
import { OptionGroup } from '../../../components/domain/OptionCard';
import { NBSP, createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { PairCard } from '../PairCard';
import { downloadWords, imagesWords } from '../pairWords';

// The setup says what it does with images for a pair whose model reads them: on, with the picture
// reader's size in the download (or the reader already here), or off at first with the cost that says
// why. A pair that reads no images says nothing.

const found = fixturePairs('card32').lists[0]?.top;
if (found === undefined || found === null) throw new Error('card32 has a top');
const base: Pair = found;
const BYTES = 907_543_520;
const en = createI18n('en');
const de = createI18n('de');

const vision = (more: Partial<PairVision>): Pair => ({ ...base, vision: { bytes: BYTES, on: true, here: false, cost: null, ...more } });

const SIZE_EN = `865.5${NBSP}MB`;
const SIZE_DE = `865,5${NBSP}MB`;

describe('the Images row of a pair', () => {
  it('says images are on, with the picture reader in the download', () => {
    expect(imagesWords(en, vision({}))).toBe(`Reads images (Vision) · picture reader ${SIZE_EN}, in the download`);
    expect(imagesWords(de, vision({}))).toBe(`Liest Bilder (Vision) · Bildleser ${SIZE_DE}, im Download`);
  });

  it('says so when the picture reader is already on this PC', () => {
    expect(imagesWords(en, vision({ here: true }))).toBe('Reads images (Vision) · picture reader already on this PC');
    expect(imagesWords(de, vision({ here: true }))).toBe('Liest Bilder (Vision) · Bildleser schon auf diesem PC');
  });

  it('states the cost of each way the setup leaves images off, with its figures', () => {
    const memory = vision({ on: false, cost: { kind: 'lowers_memory', from: 32_768, to: 16_384 } });
    expect(imagesWords(en, memory)).toBe(`Off at first · with the picture reader (${SIZE_EN}) the memory would drop from 32K to 16K · can be switched on on the model’s page`);
    expect(imagesWords(de, memory)).toBe(`Zunächst aus · mit dem Bildleser (${SIZE_DE}) sänke das Gedächtnis von 32K auf 16K · auf der Modellseite einschaltbar`);
    const room = vision({ on: false, cost: { kind: 'no_room' } });
    expect(imagesWords(en, room)).toBe(`Off at first · the picture reader (${SIZE_EN}) does not fit beside the model on this PC · can be switched on on the model’s page`);
    expect(imagesWords(de, room)).toBe(`Zunächst aus · der Bildleser (${SIZE_DE}) passt auf diesem PC nicht neben das Modell · auf der Modellseite einschaltbar`);
    const disk = vision({ on: false, cost: { kind: 'disk_short' } });
    expect(imagesWords(en, disk)).toBe(`Off at first · no room on the disk for the picture reader (${SIZE_EN}) · can be switched on on the model’s page`);
    expect(imagesWords(de, disk)).toBe(`Zunächst aus · auf dem Datenträger fehlt der Platz für den Bildleser (${SIZE_DE}) · auf der Modellseite einschaltbar`);
  });

  it('says nothing for a pair that reads no images, and for a cost this build has no words for', () => {
    expect(imagesWords(en, { ...base, vision: null })).toBeNull();
    expect(imagesWords(en, vision({ on: false, cost: null }))).toBeNull();
  });

  it('reads the wire: the reader of the shipped pairs, and a cost that is a tagged object', async () => {
    // The shipped pairs of the demo PC read images and have their reader on, as the setup turns it on where it fits.
    expect(fixturePairs('card32').lists[0]?.top?.vision).toEqual({ bytes: BYTES, on: true, here: false, cost: null });
    // A model that reads no images has no reader to speak of.
    const text = fixturePairs('card32').lists[0]?.alternatives.find((pair) => pair.id === 'gpt-oss-20b');
    expect(text?.vision).toBeNull();
    const { product } = await loadScenario('ready');
    const top = (search: string): Pair | null | undefined => withPairs(product, search).pairs.lists[0]?.top;
    // A Strata pair (Swift, the top of the demo PC) is on on every PC: its reader holds no card memory between pictures, so no cost applies.
    for (const kind of ['memory', 'room', 'disk']) expect(top(`?pairvision=${kind}`)?.vision, kind).toEqual(top('')?.vision);
    // A llama.cpp pair (Qwen3.5 4B, the top of a PC without a card; its reader is 672,423,616 bytes, 641 MiB) can be off for a cost.
    const READER = 672_423_616;
    const costs = ['memory', 'room', 'disk'].map((kind) => top(`?pairs=nocard&pairvision=${kind}`)?.vision);
    expect(costs.map((state) => state?.cost?.kind)).toEqual(['lowers_memory', 'no_room', 'disk_short']);
    // Off, the reader is in neither the download nor the figure of the memory; here, it is in the figure and not in the download.
    const [plain, here, off] = ['?pairs=nocard', '?pairs=nocard&pairvision=here', '?pairs=nocard&pairvision=room'].map(top);
    expect((plain?.download_bytes ?? 0) - (here?.download_bytes ?? 0)).toBe(READER);
    expect(off?.download_bytes).toBe(here?.download_bytes);
    expect((plain?.placement?.ram_mib ?? 0) - (off?.placement?.ram_mib ?? 0)).toBe(Math.floor(READER / 1024 ** 2));
    expect(here?.placement?.ram_mib).toBe(plain?.placement?.ram_mib);
  });
});

function html(pair: Pair, chosen: boolean, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <OptionGroup label="g" value={pair.id}>
        <PairCard pair={pair} machine={null} chosen={chosen} top />
      </OptionGroup>
    </I18nProvider>,
  );
}

const order = (out: string): string[] => [...out.matchAll(/data-fact="(\w+)"/g)].map((match) => match[1] ?? '');

describe('the card of a pair with a picture reader', () => {
  it('puts the Images row between the download and the engine, only when the pair has a reader', () => {
    const facts = order(html(vision({}), true));
    expect(facts.indexOf('images')).toBeGreaterThan(facts.indexOf('download'));
    expect(facts.indexOf('images')).toBeLessThan(facts.indexOf('engine'));
    expect(order(html({ ...base, vision: null }, true))).not.toContain('images');
  });

  it('draws the row in the chosen card in both languages, and each of the three costs', () => {
    expect(html(vision({}), true)).toContain('Reads images (Vision)');
    expect(html(vision({}), true, 'de')).toContain('Liest Bilder (Vision)');
    for (const cost of [{ kind: 'lowers_memory', from: 32_768, to: 16_384 }, { kind: 'no_room' }, { kind: 'disk_short' }] as const) {
      expect(html(vision({ on: false, cost }), true)).toContain('Off at first');
      expect(html(vision({ on: false, cost }), true, 'de')).toContain('Zunächst aus');
    }
  });

  it('marks a pair that reads images with the Images tag, folded and unfolded, and an off one with none', () => {
    for (const chosen of [true, false]) {
      expect(html(vision({}), chosen), String(chosen)).toMatch(/data-tag="images"[^>]*>Images</);
      expect(html(vision({}), chosen, 'de'), String(chosen)).toMatch(/data-tag="images"[^>]*>Bilder</);
      expect(html(vision({ on: false, cost: { kind: 'no_room' } }), chosen), String(chosen)).not.toContain('data-tag="images"');
      expect(html({ ...base, vision: null }, chosen), String(chosen)).not.toContain('data-tag="images"');
    }
  });
});

describe('the download of a pair whose model is here and whose picture reader is on the way', () => {
  it('names a download, not "None", while the reader is in it', () => {
    const here: Pair = { ...base, vision: null, already_here: 'a-row', download_bytes: BYTES, download_seconds: 73 };
    expect(downloadWords(en, here)).toBe('None · the model is on this PC');
    expect(downloadWords(en, { ...here, vision: { bytes: BYTES, on: true, here: false, cost: null } })).toContain('865.5');
    expect(downloadWords(en, { ...here, vision: { bytes: BYTES, on: true, here: true, cost: null } })).toBe('None · the model is on this PC');
    expect(downloadWords(en, { ...here, vision: { bytes: BYTES, on: false, here: false, cost: { kind: 'no_room' } } })).toBe('None · the model is on this PC');
  });
});
