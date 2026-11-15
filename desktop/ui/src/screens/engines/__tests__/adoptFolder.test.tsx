import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { LocatedRuntimeSchema, type LocatedRuntime } from '../../../api/locate';
import { locateRuntime } from '../../../api/fixtureEngines';
import { I18nProvider } from '../../../i18n/react';
import { createI18n } from '../../../i18n';
import { AdoptFolder, asksForFolder } from '../AdoptFolder';
import { shownBelow, type Look } from '../useLocate';
import { backendName } from '../words';

// The folder part of the adopt dialog, drawn for each state the look in a folder can be in. The
// dialog around it (the engine, the version, the name) is the Playwright spec's (`adopt-folder.spec.ts`);
// this is the part that says what was found, with the words of the two languages.

const noop = (): void => undefined;

const FOLDER = '/opt/engines/llama.cpp';

function answer(
  candidates: readonly { program: string; version: string | null }[],
  extra: Partial<{ more: boolean; cut: boolean; blocked: boolean; outside_environment: boolean; version_held: 'model' | 'waiting' | null; picked: string; expects: string; path: string; expected: string[] }> = {},
): LocatedRuntime {
  return LocatedRuntimeSchema.parse({
    path: FOLDER,
    picked: 'folder',
    expects: 'program',
    expected: ['llama-server'],
    candidates: candidates.map((one) => ({ ...one, runtime_dir: FOLDER })),
    ...extra,
  });
}

function draw(look: Look, over: { folder?: string | null; program?: string; choice?: number; missing?: boolean; language?: 'en' | 'de' } = {}): string {
  return renderToStaticMarkup(
    <I18nProvider language={over.language ?? 'en'}>
      <AdoptFolder
        look={look}
        folder={over.folder === undefined ? FOLDER : over.folder}
        engine="llama.cpp"
        program={over.program ?? ''}
        choice={over.choice ?? 0}
        busy={false}
        missing={over.missing ?? false}
        onChooseFolder={noop}
        onChooseFile={noop}
        onChoose={noop}
      />
    </I18nProvider>,
  );
}

describe('the folder part of the adopt dialog', () => {
  it('asks for the folder first and keeps choosing the file one press away', () => {
    const html = draw({ kind: 'idle' }, { folder: null });
    expect(html).toContain('Choose folder');
    expect(html).toContain('Folder of the engine');
    expect(html).toContain('Inference Brain finds the server program in it.');
    expect(html).toContain('Choose the file instead');
    expect(html).not.toContain('Choose another folder');
    expect(html).not.toContain('Program');
    expect(html).not.toContain('placeholder');
  });

  it('names the folder that was chosen and offers another', () => {
    const html = draw({ kind: 'idle' });
    expect(html).toContain('Choose another folder');
    expect(html).toContain(FOLDER);
  });

  it('says it is looking while the library looks', () => {
    const html = draw({ kind: 'looking', path: FOLDER });
    expect(html).toContain('Looking for the server program');
    expect(html).toContain('role="status"');
  });

  it('shows the one program found in a read-only field', () => {
    const program = `${FOLDER}/build/bin/llama-server`;
    const html = draw({ kind: 'done', path: FOLDER, found: answer([{ program, version: 'b6871' }]) }, { program });
    expect(html).toMatch(/<input[^>]*readOnly=""[^>]*value="\/opt\/engines\/llama\.cpp\/build\/bin\/llama-server"/);
    expect(html).toContain('>Program<');
    expect(html).not.toContain('role="radiogroup"');
    expect(html).not.toContain('Expected a file named');
  });

  it('lists several programs to choose from, each below the folder with its version', () => {
    const found = answer([
      { program: `${FOLDER}/bin/llama-server`, version: 'b6871' },
      { program: `${FOLDER}/build/bin/Release/llama-server`, version: null },
    ]);
    const html = draw({ kind: 'done', path: FOLDER, found }, { program: `${FOLDER}/bin/llama-server`, choice: 0 });
    expect(html).toContain('Several server programs were found');
    expect(html.match(/role="radio"/g)).toHaveLength(2);
    expect(html).toContain('bin/llama-server');
    expect(html).not.toContain(`>${FOLDER}/bin/llama-server<`);
    expect(html).toContain('b6871');
    expect(html.match(/aria-checked="true"/g)).toHaveLength(1);
    expect(html).not.toContain('readOnly');
  });

  it('says when more were found than it shows', () => {
    const found = answer([{ program: `${FOLDER}/a/llama-server`, version: 'b1' }, { program: `${FOLDER}/b/llama-server`, version: 'b2' }], { more: true });
    expect(draw({ kind: 'done', path: FOLDER, found })).toContain('More programs were found than are shown');
  });

  it('names the file that was expected when the folder holds none', () => {
    const html = draw({ kind: 'done', path: FOLDER, found: answer([]) });
    expect(html).toContain('No llama.cpp server program in this folder. Expected a file named llama-server.');
  });

  it('says in a sentence of its own that a folder or file could not be opened, and shows nothing the system said', () => {
    const html = draw({ kind: 'failed', path: FOLDER });
    expect(html).toContain('The folder or file could not be opened. Is it still there, and may it be read? Details are in the logs.');
    expect(html).not.toContain('os error');
    expect(draw({ kind: 'failed', path: FOLDER }, { language: 'de' })).toContain('Ordner oder Datei ließen sich nicht öffnen.');
  });

  it('names a Python environment, not a file called python, for an engine that lives in one', () => {
    const found = answer([], { expects: 'environment', expected: ['python'] });
    const html = draw({ kind: 'done', path: FOLDER, found });
    expect(html).toContain('No llama.cpp installation in this folder. Expected a Python environment (a .venv folder) with llama.cpp installed.');
    expect(html).not.toContain('named python');
    const german = draw({ kind: 'done', path: FOLDER, found }, { language: 'de' });
    expect(german).toContain('Erwartet wird eine Python-Umgebung (ein Ordner .venv)');
  });

  it('says a search that did not reach the end is not an empty folder', () => {
    const none = draw({ kind: 'done', path: FOLDER, found: answer([], { cut: true }) });
    expect(none).toContain('This folder is large and was not searched to the end. Choose the engine’s own folder.');
    expect(none).not.toContain('Expected a file named');
    const some = draw({ kind: 'done', path: FOLDER, found: answer([{ program: `${FOLDER}/a/llama-server`, version: 'b1' }], { cut: true }) }, { program: `${FOLDER}/a/llama-server` });
    expect(some).toContain('readOnly');
    // S-05: a program was found, so the note says that and that the rest was not looked at; it does not
    // tell the person to choose the engine's own folder, which they just did.
    expect(some).toContain('Found a/llama-server. The rest of the folder was not searched.');
    expect(some).not.toContain('was not searched to the end');
    expect(some).not.toContain('Choose the engine’s own folder');
  });

  it('says the same of several programs found in a folder that was cut, in both languages', () => {
    const two = answer(
      [
        { program: `${FOLDER}/a/llama-server`, version: 'b1' },
        { program: `${FOLDER}/b/llama-server`, version: 'b2' },
      ],
      { cut: true },
    );
    expect(draw({ kind: 'done', path: FOLDER, found: two })).toContain('Found 2 programs. The rest of the folder was not searched.');
    const german = draw({ kind: 'done', path: FOLDER, found: two }, { language: 'de' });
    expect(german).toContain('2 Programme gefunden. Der Rest des Ordners wurde nicht durchsucht.');
    expect(german).not.toContain('nicht bis zum Ende durchsucht');
    const one = answer([{ program: `${FOLDER}/a/llama-server`, version: 'b1' }], { cut: true });
    expect(draw({ kind: 'done', path: FOLDER, found: one }, { language: 'de' })).toContain('a/llama-server gefunden. Der Rest des Ordners wurde nicht durchsucht.');
  });

  it('says nothing about a cut when the search reached the end', () => {
    const html = draw({ kind: 'done', path: FOLDER, found: answer([{ program: `${FOLDER}/a/llama-server`, version: 'b1' }]) });
    expect(html).not.toContain('not searched');
  });

  it('says a file of the right name that cannot be used is there, and a picked file that cannot be run', () => {
    const folder = draw({ kind: 'done', path: FOLDER, found: answer([], { blocked: true }) });
    expect(folder).toContain('A file named llama-server is in this folder, but it cannot be used');
    expect(folder).not.toContain('Expected a file named');
    const file = draw({ kind: 'done', path: FOLDER, found: answer([], { blocked: true, picked: 'file' }) }, { folder: null });
    expect(file).toContain('This file cannot be run. Choose the engine’s program file.');
  });

  it('names the true reason when a picked program is not in an environment of its own', () => {
    const found = answer([], { blocked: true, outside_environment: true, picked: 'file', expects: 'environment', expected: ['python'], path: '/usr/bin/python3' });
    const html = draw({ kind: 'done', path: '/usr/bin/python3', found }, { folder: null });
    // The file that was refused is named: the field of the program is gone, and no folder is shown.
    expect(html).toContain('/usr/bin/python3');
    expect(html).toContain('This program is not in an environment of its own. Choose the folder of the environment or the program file in it.');
    expect(html).not.toContain('This file cannot be run');
    expect(html).not.toContain('The folder or file could not be opened');
    expect(draw({ kind: 'done', path: FOLDER, found }, { folder: null, language: 'de' })).toContain('Dieses Programm liegt nicht in einer eigenen Umgebung. Den Ordner der Umgebung wählen oder die Programmdatei darin.');
  });

  it('names a picked file that cannot be run, too', () => {
    const file = answer([], { blocked: true, picked: 'file', path: '/opt/tools/llama-server' });
    const html = draw({ kind: 'done', path: '/opt/tools/llama-server', found: file }, { folder: null });
    expect(html).toContain('/opt/tools/llama-server');
    expect(html).toContain('This file cannot be run. Choose the engine’s program file.');
  });

  it('shows the programs below the folder the library searched, which is the picked one after its links', () => {
    const found = answer(
      [
        { program: '/real/engines/llama/bin/llama-server', version: null },
        { program: '/real/engines/llama/build/llama-server', version: null },
      ],
      { path: '/real/engines/llama' },
    );
    const html = draw({ kind: 'done', path: '/home/me/link-to-llama', found }, { folder: '/home/me/link-to-llama' });
    expect(html).toContain('bin/llama-server');
    expect(html).not.toContain('>/real/engines/llama/bin/llama-server<');
  });

  it('asks for the folder when the person adopts without one', () => {
    const html = draw({ kind: 'idle' }, { folder: null, missing: true });
    expect(html).toContain('Choose the folder of the engine.');
    expect(html).toMatch(/<button[^>]*aria-describedby="[^"]*-message"/);
  });

  it('says the same in German', () => {
    const none = draw({ kind: 'done', path: FOLDER, found: answer([]) }, { language: 'de' });
    expect(none).toContain('In diesem Ordner liegt kein Serverprogramm von llama.cpp. Erwartet wird eine Datei namens llama-server.');
    const idle = draw({ kind: 'idle' }, { folder: null, language: 'de' });
    expect(idle).toContain('Ordner wählen');
    expect(idle).toContain('Stattdessen die Datei wählen');
    expect(idle).not.toContain('Choose');
  });
});

describe('the path of a program below its folder', () => {
  it('drops the folder in front, whichever separator it has', () => {
    expect(shownBelow('/opt/e/build/bin/llama-server', '/opt/e')).toBe('build/bin/llama-server');
    expect(shownBelow('/opt/e/build/bin/llama-server', '/opt/e/')).toBe('build/bin/llama-server');
    expect(shownBelow('C:\\e\\build\\bin\\llama-server.exe', 'C:\\e')).toBe('build\\bin\\llama-server.exe');
  });

  it('keeps a path that is not below the folder, and one that only shares its start', () => {
    expect(shownBelow('/usr/bin/llama-server', '/opt/e')).toBe('/usr/bin/llama-server');
    expect(shownBelow('/opt/e2/llama-server', '/opt/e')).toBe('/opt/e2/llama-server');
  });
});

describe('the fixture look in a folder, by the last part of the path', () => {
  it('finds one program with its build in an ordinary folder, and keeps the picked folder for a Python engine', async () => {
    const llama = await locateRuntime('llama-cpp', '/opt/engines/llama');
    expect(llama.picked).toBe('folder');
    expect(llama.candidates).toEqual([
      { program: '/opt/engines/llama/build/bin/llama-server', runtime_dir: '/opt/engines/llama/build/bin', version: 'b7001' },
    ]);
    const strata = await locateRuntime('strata', '/opt/engines/strata');
    expect(strata.expected).toEqual(['python']);
    expect(strata.expects).toBe('environment');
    // The version is the build record's of the checkout.
    expect(strata.candidates[0]).toEqual({ program: '/opt/engines/strata/.venv/bin/python', runtime_dir: '/opt/engines/strata', version: '0.1.44' });
    // Every engine reads its version from the folder: a build record, a package, a source tree or the program's own flag.
    expect((await locateRuntime('polystrata', '/opt/engines/poly')).candidates[0]?.version).toBe('0.1.44');
    expect((await locateRuntime('vllm', '/opt/engines/vllm-env')).candidates[0]?.version).toBe('0.11.0');
    expect((await locateRuntime('ninfer', '/opt/engines/ninfer')).candidates[0]?.version).toBe('0.3.1');
    expect((await locateRuntime('freetoken', '/opt/engines/freetoken')).candidates[0]?.version).toBe('0.1.3');
    // A folder that states no version leaves it empty for every engine.
    for (const backend of ['llama-cpp', 'strata', 'polystrata', 'ninfer', 'vllm', 'freetoken']) {
      expect((await locateRuntime(backend, '/opt/engines/unread')).candidates[0]?.version).toBeNull();
    }
    // A pick one level above the checkout: the runtime directory is the folder that holds the environment, so it is the same.
    const above = await locateRuntime('strata', '/opt/engines/strata/.venv/bin/python');
    expect(above.candidates[0]?.runtime_dir).toBe('/opt/engines/strata');
  });

  it('says what a search that was cut, a file that is locked and a model that runs look like', async () => {
    expect(await locateRuntime('llama-cpp', '/opt/engines/huge')).toMatchObject({ cut: true, candidates: [] });
    expect(await locateRuntime('llama-cpp', '/opt/engines/locked')).toMatchObject({ blocked: true, candidates: [] });
    const busy = await locateRuntime('llama-cpp', '/opt/engines/busy');
    expect(busy.version_held).toBe('model');
    expect(busy.candidates[0]?.version).toBeNull();
    const waiting = await locateRuntime('llama-cpp', '/opt/engines/waiting');
    expect(waiting.version_held).toBe('waiting');
    expect(waiting.candidates[0]?.version).toBeNull();
    expect(await locateRuntime('strata', '/usr/bin/python3')).toMatchObject({ picked: 'file', blocked: true, outside_environment: true, candidates: [] });
  });

  it('reads the version of a picked file only when it has the engine’s own name', async () => {
    expect((await locateRuntime('llama-cpp', '/opt/tools/llama-server')).candidates[0]?.version).toBe('b7001');
    expect((await locateRuntime('llama-cpp', '/opt/tools/my-server')).candidates[0]?.version).toBeNull();
  });

  it('answers each state the dialog tells apart', async () => {
    expect((await locateRuntime('llama-cpp', '/opt/engines/empty')).candidates).toEqual([]);
    expect((await locateRuntime('llama-cpp', '/opt/engines/several')).candidates).toHaveLength(3);
    expect((await locateRuntime('llama-cpp', '/opt/engines/unread')).candidates[0]?.version).toBeNull();
    const file = await locateRuntime('llama-cpp', '/usr/local/bin/llama-server');
    expect(file.picked).toBe('file');
    expect(file.candidates[0]).toMatchObject({ program: '/usr/local/bin/llama-server', runtime_dir: '/usr/local/bin' });
    await expect(locateRuntime('llama-cpp', '/opt/engines/missing')).rejects.toMatchObject({
      message: 'cannot look at /opt/engines/missing: No such file or directory (os error 2)',
    });
  });
});

describe('the name of an engine in the adopt dialog', () => {
  it('is the engine’s own name in both languages, never the id the catalog writes', () => {
    for (const language of ['en', 'de'] as const) {
      const i18n = createI18n(language);
      expect(backendName(i18n, 'llama-cpp', 'llama')).toBe('llama.cpp');
      expect(backendName(i18n, 'strata', 'strata')).toBe('Strata');
      expect(backendName(i18n, 'polystrata', 'strata')).toBe('PolyStrata');
      expect(backendName(i18n, 'freetoken', 'freetoken')).toBe('FreeToken');
    }
  });

  it('says a flavour by its own name where the engine is named in a sentence', () => {
    const found = answer([], { expects: 'environment' });
    const html = renderToStaticMarkup(
      <I18nProvider language="en">
        <AdoptFolder
          look={{ kind: 'done', path: FOLDER, found }}
          folder={FOLDER}
          engine={backendName(createI18n('en'), 'polystrata', 'strata')}
          program=""
          choice={0}
          busy={false}
          missing={false}
          onChooseFolder={noop}
          onChooseFile={noop}
          onChoose={noop}
        />
      </I18nProvider>,
    );
    expect(html).toContain('No PolyStrata installation in this folder.');
    expect(html).not.toContain('polystrata');
  });
});

describe('the request to choose the folder', () => {
  it('stands only while no folder is chosen; a chosen folder that holds no engine is said by the warning under it', () => {
    const base = { asked: true, missingProgram: true, looking: false };
    expect(asksForFolder({ ...base, folder: null })).toBe(true);
    expect(asksForFolder({ ...base, folder: 'C:/docs' })).toBe(false);
    expect(asksForFolder({ ...base, looking: true, folder: null })).toBe(false);
    expect(asksForFolder({ ...base, asked: false, folder: null })).toBe(false);
  });
});
