import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import type { InstallPlan, JobSnapshot } from '../../../api';
import { InstallPlanSchema } from '../../../api/engines';
import { engineFacts, withPlatform } from '../../../api/fixtureEngines';
import { loadScenario } from '../../../api/fixtureData';
import { isSourceBuilt, sourceBuildPlan, sourceBuildScript } from '../../../api/fixtureSourceBuild';
import { JobSnapshotSchema } from '../../../api/schemas';
import { TooltipProvider } from '../../../components/ui/Tooltip';
import { createI18n, de, en } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { faultOf } from '../faults';
import { InstallProgress } from '../InstallProgress';
import { overview, type Missing, type Row } from '../model';
import { overallOf, partSizes } from '../parts';
import { archivesOf, planOf, sourceOf } from '../plan';
import { SidePanel } from '../SidePanel';
import { StatusCell } from '../StatusCell';
import { noteWords } from '../words';

// Edge0 and NInfer are built on a Linux PC from pinned source. The plan is of `kind:
// "source_build"` (the parts come down like the archives of Strata's, then tools of the PC compile
// them), the job has a stage of its own with no bytes and no percent, and the install can end for five
// reasons the window words. The plan here is the fixture's, which copies the shape of `InstallSource::SourceBuild`.

const EDGE0_PARTS = [38_567_152, 37_513_049, 96_941_706, 216_816_170];

const edge0 = (): InstallPlan => sourceBuildPlan('edge0-0.3.2', 'edge0', '0.3.2');

const job = (change: Partial<JobSnapshot> = {}): JobSnapshot => ({
  id: 'j1',
  label: 'Install Edge0 0.3.2',
  stage: 'building',
  status: 'running',
  progress: null,
  downloaded_bytes: 0,
  total_bytes: null,
  message: 'Building the engine',
  log_path: '',
  error: null,
  result: null,
  setup: null,
  ...change,
});

const failed = (result: Record<string, string>): JobSnapshot => job({ stage: 'installing', status: 'failed', error: 'a sentence of the daemon', result });

describe('the plan that builds from source', () => {
  it('names the host of every part, once, and reads the sizes of the parts like those of archives', () => {
    expect(sourceOf(edge0())).toEqual({ kind: 'build', host: 'codeload.github.com, github.com' });
    expect(archivesOf(edge0()).map((part) => part.bytes)).toEqual(EDGE0_PARTS);
    expect(archivesOf(edge0()).map((part) => part.url).every((url) => url.startsWith('https://'))).toBe(true);
    expect(sourceOf(sourceBuildPlan('ninfer-06013e6', 'ninfer', '06013e6'))).toEqual({ kind: 'build', host: 'codeload.github.com' });
  });

  it('adds the sizes up for the line "Download" and for the bar over all the parts', () => {
    expect(edge0().known_download_bytes).toBe(389_838_077);
    expect(partSizes(edge0())).toEqual(EDGE0_PARTS);
    // The job reports each part on its own; the window shows one figure for the whole install.
    const second = overallOf(job({ stage: 'downloading', downloaded_bytes: 18_756_524, total_bytes: 37_513_049 }), partSizes(edge0()));
    expect(second.total_bytes).toBe(389_838_077);
    expect(second.downloaded_bytes).toBe(38_567_152 + 18_756_524);
  });

  it('has no sizes to add up for a plan of one part, and no host for a plan with no part', () => {
    expect(partSizes(sourceBuildPlan('ninfer-06013e6', 'ninfer', '06013e6'))).toEqual([]);
    expect(sourceOf({ ...edge0(), source: { kind: 'source_build', parts: [] } })).toEqual({ kind: 'unknown' });
    expect(archivesOf({ ...edge0(), source: { kind: 'source_build' } })).toEqual([]);
  });

  it('is read from what the daemon writes, with its needs, steps and outputs, and goes back unchanged', () => {
    const wire = JSON.parse(JSON.stringify(edge0())) as unknown;
    const parsed = InstallPlanSchema.parse(wire);
    expect(parsed.source).toMatchObject({ kind: 'source_build', needs: { cmake: '3.24', cuda: '13.0' }, executable: 'edge0-infer' });
    expect(parsed.source).toEqual(edge0().source);
    expect(planOf(job({ status: 'succeeded', stage: 'complete', result: wire as never }))?.backend).toBe('edge0');
  });

  it('is the engines Linux builds, and only those', () => {
    expect(['edge0', 'ninfer'].every(isSourceBuilt)).toBe(true);
    expect(['strata', 'polystrata', 'llama-cpp', 'vllm', 'freetoken'].some(isSourceBuilt)).toBe(false);
  });
});

describe('the job of an install that builds', () => {
  it('reads the stage "building" from the daemon', () => {
    const read = JobSnapshotSchema.parse({ ...job(), stage: 'building' });
    expect(read.stage).toBe('building');
  });

  it('brings the parts down, builds with no bytes, and checks and publishes last', () => {
    const script = sourceBuildScript(edge0()) ?? [];
    const stages = script.map((step) => step.stage);
    expect(stages[0]).toBe('downloading');
    expect(stages.slice(-2)).toEqual(['validating', 'publishing']);
    const building = script.filter((step) => step.stage === 'building');
    expect(building.length).toBeGreaterThan(1);
    expect(building.every((step) => step.total_bytes === null && step.downloaded_bytes === 0 && step.progress === null)).toBe(true);
    expect(stages.indexOf('building')).toBeGreaterThan(stages.lastIndexOf('extracting') - 1);
    expect(sourceBuildScript({ ...edge0(), source: { kind: 'archive', url: 'https://one.example/a.tar.gz' } })).toBeNull();
  });
});

describe('the engines screen on Linux', () => {
  async function missing(backend: string): Promise<{ readonly row: Missing; readonly view: ReturnType<typeof overview>; readonly product: ReturnType<typeof withPlatform> }> {
    const loaded = await loadScenario('empty');
    const product = withPlatform(loaded.product, 'linux');
    const view = overview({ product, dashboard: loaded.dashboard, facts: engineFacts(product, 'linux', false) });
    const row = view.families.flatMap((family) => family.rows).find((entry): entry is Missing => entry.kind === 'missing' && entry.backend === backend);
    if (row === undefined) throw new Error(`no row ${backend}`);
    return { row, view, product };
  }

  function status(row: Row, running: JobSnapshot, language: 'en' | 'de'): string {
    return renderToStaticMarkup(
      <I18nProvider language={language}>
        <StatusCell row={row} system="linux" job={running} />
      </I18nProvider>,
    );
  }

  it('offers an install for the Linux recipes, with the sentences the product writes, worded in both languages', async () => {
    for (const backend of ['edge0', 'polystrata', 'ninfer']) {
      const { row } = await missing(backend);
      expect(row.installable, backend).toBe(true);
      expect(row.requirements.length, backend).toBeGreaterThan(0);
      for (const sentence of [...row.requirements, ...row.limitations]) {
        expect(noteWords(createI18n('de'), sentence), `${backend}: ${sentence}`).not.toBe(sentence);
      }
    }
  });

  it('still says that an engine cannot be installed automatically on a system that has no recipe for it', async () => {
    const { row } = await missing('ninfer');
    const none = { ...row, installable: false };
    const draw = (language: 'en' | 'de'): string =>
      renderToStaticMarkup(
        <I18nProvider language={language}>
          <StatusCell row={none} system="linux" job={null} />
        </I18nProvider>,
      );
    expect(draw('en')).toContain('Cannot be installed automatically');
    expect(draw('de')).toContain('Lässt sich nicht automatisch installieren');
    expect(status(row, job({ stage: 'queued' }), 'en')).not.toContain('Cannot be installed automatically');
  });

  it('says in the status cell that the engine is built on this PC, with no percent and no bar', async () => {
    const { row } = await missing('edge0');
    const english = status(row, job(), 'en');
    expect(english).toContain('Building on this PC');
    expect(english).not.toContain('Installing');
    expect(english).not.toContain('Preparing');
    expect(english).not.toContain('role="progressbar"');
    expect(english).not.toContain('%');
    const german = status(row, job(), 'de');
    expect(german).toContain('Wird auf diesem PC gebaut');
    expect(german).not.toContain('Wird installiert');
  });

  it('shows the measured download in the status cell', async () => {
    const { row } = await missing('edge0');
    const html = status(row, job({ stage: 'downloading', progress: 0.5, downloaded_bytes: 10, total_bytes: 20 }), 'en');
    expect(html).toContain('Downloading');
    expect(html).toContain('50%');
    expect(html).toContain('role="progressbar"');
    expect(html).not.toContain('Building on this PC');
    const completeDownload = status(row, job({ stage: 'downloading', progress: 0.99, downloaded_bytes: 20, total_bytes: 20 }), 'en');
    expect(completeDownload).toContain('aria-valuenow="100"');
    const unknownSize = status(row, job({ stage: 'downloading', progress: null, downloaded_bytes: 20, total_bytes: null }), 'en');
    expect(unknownSize).not.toContain('role="progressbar"');
    expect(unknownSize).not.toContain('%');
  });

  it.each([
    ['verifying', 'Verifying checksum', 'Prüfsumme wird geprüft'],
    ['extracting', 'Unpacking', 'Wird entpackt'],
    ['validating', 'Checking', 'Wird getestet'],
    ['publishing', 'Finishing', 'Wird abgeschlossen'],
  ] as const)('shows the %s stage without the previous transfer in the row and install card', async (stage, enLabel, deLabel) => {
    const { row } = await missing('edge0');
    const running = job({ stage, progress: 1, downloaded_bytes: 4096, total_bytes: 4096 });
    for (const [language, text, cancel] of [['en', enLabel, 'Cancel'], ['de', deLabel, 'Abbrechen']] as const) {
      const panel = renderToStaticMarkup(
        <I18nProvider language={language}><InstallProgress job={running} onCancel={() => undefined} /></I18nProvider>,
      );
      for (const surface of [panel, status(row, running, language)]) {
        expect(surface).toContain(text);
        expect(surface).not.toContain('role="progressbar"');
        expect(surface).not.toContain('%');
        expect(surface).not.toMatch(/(?:KB|KiB|MB|MiB)\b/);
      }
      expect(panel).toContain(cancel);
    }
  });

  it('says it in the side panel as well, and keeps the way out', async () => {
    const { row, view, product } = await missing('edge0');
    const noop = (): void => undefined;
    const draw = (language: 'en' | 'de'): string =>
      renderToStaticMarkup(
        <I18nProvider language={language}>
          <TooltipProvider>
            <SidePanel
              row={row}
              overview={view}
              product={product}
              family="Edge0"
              engine="Edge0"
              job={job()}
              onOffers={null}
              onCheckNow={null}
              offersState={{ kind: 'idle' } as never}
              engineName={() => 'Edge0'}
              onRepair={noop}
              onSwitch={noop}
              onCheckAgain={noop}
              onCancel={noop}
              onInstall={noop}
              onAdopt={noop}
              onRemove={noop}
              onMove={noop}
            />
          </TooltipProvider>
        </I18nProvider>,
      );
    const english = draw('en');
    expect(english).toContain('Building on this PC');
    expect(english).toContain('Cancel');
    expect(english).not.toContain('Installing');
    expect(english).not.toContain('role="progressbar"');
    expect(draw('de')).toContain('Wird auf diesem PC gebaut');
  });

  it('says it in the install card on its own, and shows the bar of a download beside the stage', () => {
    const draw = (running: JobSnapshot, language: 'en' | 'de'): string =>
      renderToStaticMarkup(
        <I18nProvider language={language}>
          <InstallProgress job={running} onCancel={() => undefined} />
        </I18nProvider>,
      );
    expect(draw(job(), 'en')).toContain('Building on this PC');
    expect(draw(job(), 'en')).not.toContain('role="progressbar"');
    const downloading = draw(job({ stage: 'downloading', progress: 0.25, downloaded_bytes: 5, total_bytes: 20 }), 'de');
    expect(downloading).toContain('Lädt herunter');
    expect(downloading).toContain('role="progressbar"');
    expect(downloading).not.toContain('Wird auf diesem PC gebaut');
  });
});

describe('why a build stopped', () => {
  const worded = (result: Record<string, string>, language: 'en' | 'de'): string | null => {
    const fault = faultOf(failed(result));
    return fault === null ? null : createI18n(language).dynamic(fault.key, fault.values);
  };

  it('names the programs that are missing, in both languages', () => {
    const result = { error_code: 'build_tools_missing', wanted: 'nvcc, ninja' };
    expect(faultOf(failed(result))?.values).toEqual({ found: '', wanted: 'nvcc, ninja' });
    expect(worded(result, 'en')).toBe('Building this engine needs tools that are missing on this PC: nvcc, ninja. Install them with the system’s package manager and try again.');
    expect(worded(result, 'de')).toBe('Zum Bauen dieser Engine fehlen auf diesem PC Werkzeuge: nvcc, ninja. Über die Paketverwaltung des Systems installieren und es erneut versuchen.');
  });

  it('names the tool that is too old and the version that is needed', () => {
    const result = { error_code: 'build_tool_old', found: 'CMake 3.22.1', wanted: '3.24' };
    expect(worded(result, 'en')).toBe('CMake 3.22.1 is too old to build this engine. Version 3.24 or newer is needed. Update it and try again.');
    expect(worded(result, 'de')).toBe('CMake 3.22.1 ist zu alt, um diese Engine zu bauen. Nötig ist Version 3.24 oder neuer. Aktualisieren und es erneut versuchen.');
  });

  it('names the CUDA compiler that makes faulty code and the one that is needed', () => {
    const result = { error_code: 'build_compiler_refused', found: '13.2.51', wanted: '13.2.86' };
    expect(worded(result, 'en')).toBe('The CUDA compiler nvcc 13.2.51 on this PC produces faulty code for RTX 50 series cards. Update the CUDA Toolkit to one whose nvcc is 13.2.86 or newer and try again.');
    expect(worded(result, 'de')).toBe('Der CUDA-Compiler nvcc 13.2.51 auf diesem PC erzeugt für Karten der RTX-50-Serie fehlerhaften Code. Das CUDA Toolkit auf eine Version aktualisieren, deren nvcc 13.2.86 oder neuer ist, und es erneut versuchen.');
  });

  it('names the development libraries that are missing', () => {
    const result = { error_code: 'build_libraries_missing', wanted: 'hwloc, liburing' };
    expect(worded(result, 'en')).toBe('Building this engine needs development libraries that are missing on this PC: hwloc, liburing. Install them with the system’s package manager and try again.');
    expect(worded(result, 'de')).toBe('Zum Bauen dieser Engine fehlen auf diesem PC Entwicklungsbibliotheken: hwloc, liburing. Über die Paketverwaltung des Systems installieren und es erneut versuchen.');
  });

  it('points to the logs when the build itself failed, with nothing of the build in the sentence', () => {
    const result = { error_code: 'build_failed' };
    expect(worded(result, 'en')).toBe('Building the engine failed. Details are in the logs.');
    expect(worded(result, 'de')).toBe('Das Bauen der Engine ist fehlgeschlagen. Details stehen in den Logs.');
  });

  it('says a plan that is not the one of this PC any more is to be asked for again', () => {
    const result = { error_code: 'plan_not_current' };
    expect(faultOf(failed(result))?.values).toEqual({ found: '', wanted: '' });
    expect(worded(result, 'en')).toBe('The install plan no longer matches this PC. Open the engines list again and start the installation from there.');
    expect(worded(result, 'de')).toBe('Der Installationsplan passt nicht mehr zu diesem PC. Die Engine-Liste neu öffnen und die Installation von dort aus starten.');
  });
});

describe('the sentences the product writes about an engine it builds', () => {
  /** [the English text of `notes.rs`, its German words]: the catalog's English is the key, so one copy of it. */
  const NOTES: readonly (readonly [string, string])[] = [
    [
      'Linux on a 64-bit PC and an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.65 or newer.',
      'Linux auf einem 64-Bit-PC und eine NVIDIA RTX der Serie 20, 30, 40 oder 50 mit Treiber 580.65 oder neuer.',
    ],
    [
      'Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer.',
      'Linux auf einem 64-Bit-PC und eine NVIDIA GeForce RTX 5090 mit Treiber 580.65 oder neuer.',
    ],
    [
      'The CUDA Toolkit 13 (nvcc), CMake 3.24 or newer, Ninja and a C++ compiler must be installed on this PC. Inference Brain installs none of them.',
      'CUDA Toolkit 13 (nvcc), CMake ab 3.24, Ninja und ein C++-Compiler müssen auf diesem PC installiert sein. Inference Brain installiert nichts davon.',
    ],
    [
      'The CUDA Toolkit 13.1 or newer (nvcc), CMake 3.28 or newer, Ninja, a C++20 compiler, pkg-config and the development packages of FFmpeg, hwloc, liburing, libjpeg and libcurl must be installed on this PC. Inference Brain installs none of them.',
      'CUDA Toolkit ab 13.1 (nvcc), CMake ab 3.28, Ninja, ein C++20-Compiler, pkg-config und die Entwicklungspakete von FFmpeg, hwloc, liburing, libjpeg und libcurl müssen auf diesem PC installiert sein. Inference Brain installiert nichts davon.',
    ],
    [
      'Inference Brain downloads the engine’s source and builds it on this PC. That takes several minutes and keeps every processor core busy. The engine then uses the CUDA libraries of that toolkit, so the toolkit has to stay installed.',
      'Inference Brain lädt den Quellcode der Engine herunter und baut ihn auf diesem PC. Das dauert einige Minuten und lastet alle Prozessorkerne aus. Die Engine nutzt danach die CUDA-Bibliotheken dieses Toolkits; es muss deshalb installiert bleiben.',
    ],
    [
      'Inference Brain builds edge0-infer and its edge0-strata engine, but installs no model. The Edge0 model folder is a separate download of about 98 GB.',
      'Inference Brain baut edge0-infer und dessen Engine edge0-strata, installiert aber kein Modell. Der Edge0-Modellordner ist ein eigener Download von etwa 98 GB.',
    ],
  ];

  it('are worded in English as they are written and in German as the catalog says', () => {
    for (const [english, german] of NOTES) {
      expect(noteWords(createI18n('en'), english)).toBe(english);
      expect(noteWords(createI18n('de'), english)).toBe(german);
    }
  });

  it('leave a sentence this build does not know as the product wrote it', () => {
    expect(noteWords(createI18n('de'), 'The CUDA Toolkit 14 must be installed on this PC.')).toBe('The CUDA Toolkit 14 must be installed on this PC.');
  });

  it('are in the catalogs under keys of their own, and the plan intro says what a build does', () => {
    expect(en.engines.plan.introBuild).toBe('Inference Brain downloads the source, builds it on this PC, checks it and keeps it for itself. No model is loaded.');
    expect(de.engines.plan.introBuild).toBe(
      'Inference Brain lädt den Quellcode herunter, baut ihn auf diesem PC, prüft das Ergebnis und legt es in seinem eigenen Ordner ab. Kein Modell wird geladen.',
    );
    expect([en.engines.status.building, de.engines.status.building]).toEqual(['Building on this PC', 'Wird auf diesem PC gebaut']);
    expect([en.engines.stage.building, de.engines.stage.building]).toEqual(['Building', 'Wird gebaut']);
    expect([en.wizard.recommend.progress.building, de.wizard.recommend.progress.building]).toEqual(['Building the engine on this PC', 'Engine wird auf diesem PC gebaut']);
  });
});
