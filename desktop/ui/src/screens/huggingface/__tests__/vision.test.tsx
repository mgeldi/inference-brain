import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { DownloadResultSchema, SearchHitsSchema, type RepoHit } from '../../../api/huggingface';
import { searchHits } from '../../../api/fixtureHuggingFace';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { readsImages } from '../model';
import { Results } from '../Results';

// A repository whose files hold a picture reader (a projector file) is a model that reads images:
// the result and the open repository say so, and a download that added a row says what became of the
// reader beside it.

const ASTER = 'acme-labs/Aster-35B-A3B-GGUF';

async function repos(query: string): Promise<readonly RepoHit[]> {
  const ready = await loadScenario('ready');
  return SearchHitsSchema.parse(searchHits(ready.product, query)).repos;
}

function html(hits: readonly RepoHit[], language: 'en' | 'de' = 'en'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <Results query="x" returnTo={null} repos={hits} gpuGb={24} markGb={24} onOpen={() => undefined} />
    </I18nProvider>,
  );
}

describe('the Images tag of a repository', () => {
  it('follows a projector file among its files, and nothing else', async () => {
    const hits = await repos('aster');
    const aster = hits.find((hit) => hit.repo === ASTER);
    expect(aster).toBeDefined();
    if (aster === undefined) return;
    expect(readsImages(aster)).toBe(true);
    expect(readsImages({ ...aster, files: aster.files.filter((file) => file.role !== 'projector') })).toBe(false);
    expect(readsImages({ ...aster, files: [] })).toBe(false);
  });

  it('is on the result of such a repository, in both languages, and on no other', async () => {
    const hits = [...(await repos('aster')), ...(await repos('iron'))];
    expect(hits.length).toBeGreaterThan(1);
    const only = hits.filter(readsImages);
    expect(only.map((hit) => hit.repo)).toEqual([ASTER]);
    expect(html(only)).toContain('>Images<');
    expect(html(only, 'de')).toContain('>Bilder<');
    expect(html(hits.filter((hit) => !readsImages(hit)))).not.toContain('>Images<');
  });
});

describe('what became of the picture reader after a download that added a row', () => {
  const done = { repo: ASTER, file: 'a.gguf', path: '/m/a.gguf', bytes: 1, sha256: 'ab', licence: 'apache-2.0' };

  it('reads the word, and nothing where nothing was decided', () => {
    for (const word of ['on', 'off', 'failed'] as const) {
      expect(DownloadResultSchema.parse({ ...done, vision: word }).vision).toBe(word);
    }
    expect(DownloadResultSchema.parse(done).vision).toBeNull();
    expect(DownloadResultSchema.parse({ ...done, vision: 'later' }).vision).toBeNull();
    expect(DownloadResultSchema.parse({ ...done, vision: 'failed', vision_error: 'checksum' }).vision_error).toBe('checksum');
  });

  it('has a line for each word, in both languages', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    expect(en.t('hf.done.visionOn')).toBe('Reads images: the picture reader was fetched with it.');
    expect(en.t('hf.done.visionOff')).toBe('Images are off: the picture reader does not fit easily. “Understand images” on the model’s page switches them on.');
    expect(en.t('hf.done.visionFailed')).toBe('The picture reader could not be fetched. The model works without it; “Understand images” on its page tries again.');
    expect(de.t('hf.done.visionOn')).toBe('Liest Bilder: Der Bildleser wurde mitgeladen.');
    expect(de.t('hf.done.visionOff')).toBe('Bilder sind aus: Der Bildleser passt nicht ohne Weiteres. „Bilder verstehen“ auf der Modellseite schaltet sie ein.');
    expect(de.t('hf.done.visionFailed')).toBe('Der Bildleser ließ sich nicht laden. Das Modell läuft ohne ihn; „Bilder verstehen“ auf seiner Seite versucht es erneut.');
  });
});
