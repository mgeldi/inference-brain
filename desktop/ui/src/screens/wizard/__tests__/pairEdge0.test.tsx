import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import { fixturePairs, withPairs } from '../../../api/fixturePairs';
import type { Pair } from '../../../api/pairs';
import { OptionGroup } from '../../../components/domain/OptionCard';
import { NBSP, createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { PairCard } from '../PairCard';
import { downloadWords, engineWords, imagesWords } from '../pairWords';

// The pair of the released Edge0 folder (145B Q3_K) reads images like any other pair whose model has a
// picture reader: the Images row and the tag on its card. Its reader (`mmproj-BF16.gguf`, 907,543,008
// bytes, pinned beside the folder) runs on the processor, so it is on on every PC and takes nothing of
// the card; only the disk can leave it off.

const READER = 907_543_008;
const SIZE_EN = `865.5${NBSP}MB`;
const SIZE_DE = `865,5${NBSP}MB`;
const en = createI18n('en');
const de = createI18n('de');

const top = fixturePairs('edge0').lists[0]?.top;
if (top === undefined || top === null) throw new Error('the edge0 scenario has a top pair');
const edge0: Pair = top;

function html(pair: Pair, chosen: boolean, language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <OptionGroup label="g" value={pair.id}>
        <PairCard pair={pair} machine={null} chosen={chosen} top />
      </OptionGroup>
    </I18nProvider>,
  );
}

describe('the Edge0 pair of the fixture', () => {
  it('is the released folder on Edge0, with its picture reader in the download and images on', () => {
    expect(edge0).toMatchObject({ id: 'edge0-145b-q3k', backend: 'edge0', role: 'recommended' });
    expect(edge0.vision).toEqual({ bytes: READER, on: true, here: false, cost: null });
    expect(edge0.download_bytes).toBe((edge0.size_bytes ?? 0) + READER);
    expect(engineWords(en, edge0)).toContain('Edge0');
  });

  it('puts nothing of the reader on the card: the figures of the placement are the model’s alone', () => {
    // 20,480 MiB on the card and 53,248 MiB of system memory are what the judge says of the model.
    expect(edge0.placement).toMatchObject({ kind: 'experts_in_memory', card_mib: 20_480, ram_mib: 53_248 });
  });
});

describe('the Images row and tag of the Edge0 card', () => {
  it('says images are on, with the reader in the download, in both languages', () => {
    expect(imagesWords(en, edge0)).toBe(`Reads images (Vision) · picture reader ${SIZE_EN}, in the download`);
    expect(imagesWords(de, edge0)).toBe(`Liest Bilder (Vision) · Bildleser ${SIZE_DE}, im Download`);
  });

  it('draws the row and the tag on the card, chosen or folded, in both languages', () => {
    for (const chosen of [true, false]) {
      expect(html(edge0, chosen), String(chosen)).toMatch(/data-tag="images"[^>]*>Images</);
      expect(html(edge0, chosen, 'de'), String(chosen)).toMatch(/data-tag="images"[^>]*>Bilder</);
    }
    expect(html(edge0, true)).toContain('Reads images (Vision)');
    expect(html(edge0, true, 'de')).toContain('Liest Bilder (Vision)');
    expect(html(edge0, true)).toContain('data-fact="images"');
  });

  it('names the reader in the size of the download beside the folder, where it is not here yet', () => {
    expect(downloadWords(en, edge0)).toContain(`${(edge0.download_bytes / 1024 ** 3).toFixed(1)}${NBSP}GB`);
  });
});

describe('what `?pairvision=` can say of an Edge0 pair', () => {
  async function pair(search: string): Promise<Pair | null | undefined> {
    const { product } = await loadScenario('ready');
    return withPairs(product, `?pairs=edge0${search}`).pairs.lists[0]?.top;
  }

  it('leaves it on whatever the memory or the room would say, since the reader takes nothing of the card', async () => {
    const plain = await pair('');
    for (const kind of ['memory', 'room']) expect((await pair(`&pairvision=${kind}`))?.vision, kind).toEqual(plain?.vision);
  });

  it('turns it off for the disk, with the card’s figures as they were, and names the cost', async () => {
    const [plain, disk] = [await pair(''), await pair('&pairvision=disk')];
    expect(disk?.vision).toEqual({ bytes: READER, on: false, here: false, cost: { kind: 'disk_short' } });
    expect(disk?.placement).toEqual(plain?.placement);
    expect((plain?.download_bytes ?? 0) - (disk?.download_bytes ?? 0)).toBe(READER);
    expect(disk && imagesWords(en, disk)).toBe(`Off at first · no room on the disk for the picture reader (${SIZE_EN}) · can be switched on on the model’s page`);
    expect(disk && html(disk, true)).not.toContain('data-tag="images"');
  });

  it('says the reader is already here when it is, with nothing of it in the download', async () => {
    const [plain, here] = [await pair(''), await pair('&pairvision=here')];
    expect(here?.vision).toEqual({ bytes: READER, on: true, here: true, cost: null });
    expect((plain?.download_bytes ?? 0) - (here?.download_bytes ?? 0)).toBe(READER);
  });
});
