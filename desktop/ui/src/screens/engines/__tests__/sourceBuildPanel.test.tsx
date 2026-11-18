import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { engineFacts, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n, de, en } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { MissingCard } from '../MissingCard';
import { overview, type Missing } from '../model';
import { builtHere, noteWords } from '../words';

// The side panel of an engine that is not installed says what an install does. For an engine the product
// builds on this PC it does not say "downloads it": it says that the source comes down and is built here.
// What tells the window is the product's own sentence among the engine's limitations (`LINUX_BUILT_HERE`).

async function missing(backend: string, platform: 'linux' | 'windows'): Promise<Missing> {
  const loaded = await loadScenario('empty');
  const product = withPlatform(loaded.product, platform);
  const view = overview({ product, dashboard: loaded.dashboard, facts: engineFacts(product, platform, false) });
  const row = view.families.flatMap((family) => family.rows).find((entry): entry is Missing => entry.kind === 'missing' && entry.backend === backend);
  if (row === undefined) throw new Error(`no row ${backend}`);
  return row;
}

function panel(row: Missing, language: 'en' | 'de'): string {
  return renderToStaticMarkup(
    <I18nProvider language={language}>
      <TooltipProvider>
        <MissingCard row={row} engine="Edge0" job={null} onCancel={() => undefined} onInstall={() => undefined} onAdopt={() => undefined} />
      </TooltipProvider>
    </I18nProvider>,
  );
}

describe('the sentence of the product that an engine is built on this PC', () => {
  it('is on the three engines Linux builds and on no other', async () => {
    for (const backend of ['edge0', 'polystrata', 'ninfer']) expect(builtHere((await missing(backend, 'linux')).limitations), backend).toBe(true);
    for (const backend of ['llama-cpp', 'strata', 'vllm', 'freetoken', 'basalt']) expect(builtHere((await missing(backend, 'linux')).limitations), backend).toBe(false);
    // Windows downloads a finished engine for every one of them.
    for (const backend of ['edge0', 'polystrata', 'ninfer']) expect(builtHere((await missing(backend, 'windows')).limitations), backend).toBe(false);
  });
});

describe('the intro of the side panel of an engine that is not installed', () => {
  it('says that the engine is built on this PC, in both languages, where the product builds it', async () => {
    const row = await missing('edge0', 'linux');
    const english = panel(row, 'en');
    expect(english).toContain('it downloads the source, builds it on this PC, checks it and keeps it in its own folder');
    expect(english).not.toContain('it downloads it, checks it');
    const german = panel(row, 'de');
    expect(german).toContain('Es lädt den Quellcode herunter, baut ihn auf diesem PC, prüft das Ergebnis und legt es in seinem eigenen Ordner ab');
    expect(german).not.toContain('Es lädt sie herunter, prüft sie');
  });

  it('keeps the words of a download for an engine the product downloads', async () => {
    const english = panel(await missing('llama-cpp', 'linux'), 'en');
    expect(english).toContain('it downloads it, checks it and keeps it in its own folder');
    expect(english).not.toContain('builds it on this PC');
    expect(panel(await missing('edge0', 'windows'), 'en')).toContain('it downloads it, checks it and keeps it in its own folder');
  });

  it('says it beside an engine of the person’s own as well', async () => {
    const row = { ...(await missing('ninfer', 'linux')), beside: true, pinned: '64d10fb' };
    expect(panel(row, 'en')).toContain('Beside your own');
    expect(panel(row, 'en')).toContain('downloads the source of the tested version, builds it on this PC and looks after it');
    expect(panel(row, 'de')).toContain('lädt den Quellcode der getesteten Version herunter, baut ihn auf diesem PC und kümmert sich um sie');
    const download = { ...(await missing('llama-cpp', 'linux')), beside: true, pinned: 'b12000' };
    expect(panel(download, 'en')).toContain('downloads the tested version and looks after it');
  });

  it('has twins in both catalogs that name no download and carry the engine', () => {
    expect(en.engines.panel.installableBuild).toContain('{engine}');
    expect(de.engines.panel.installableBuild).toContain('{engine}');
    expect(en.engines.beside.lineBuild).toContain('{engine}');
    expect(de.engines.beside.lineBuild).toContain('{engine}');
  });
});

describe('the .ninfer artefact sentence of the Linux build', () => {
  const SENTENCE = 'This build requires a version 3 .ninfer model artifact.';

  it('is worded in German and left as written in English', () => {
    expect(noteWords(createI18n('en'), SENTENCE)).toBe(SENTENCE);
    expect(noteWords(createI18n('de'), SENTENCE)).toBe('Dieser Build braucht ein .ninfer-Modellartefakt der Version 3.');
  });

  it('is on the NInfer row of Linux, and its German words are found there', async () => {
    const row = await missing('ninfer', 'linux');
    expect(row.limitations).toContain(SENTENCE);
    for (const sentence of [...row.requirements, ...row.limitations]) {
      expect(noteWords(createI18n('de'), sentence), sentence).not.toBe(sentence);
    }
  });

  it('keeps the Windows sentence of the same limit apart', () => {
    expect(noteWords(createI18n('de'), 'This Windows build requires a version 3 .ninfer model artifact.')).toBe('Dieser Windows-Build braucht eine .ninfer-Modelldatei im Format der Version 3.');
  });
});
