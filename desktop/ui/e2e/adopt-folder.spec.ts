import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Adopting an engine by its folder (R2-2): the person picks the folder, the library finds the server
// program in it and reads its version, and nothing asks for the path of a file. The fixture answers
// the look by the last part of the path (`fixtureEngines.ts`: `empty`, `several`, `unread`,
// `missing`; a program's own name is a picked file). Screenshots go to target/desktop-shots/adopt-folder/.

type Theme = (typeof THEMES)[number];

interface Fixture {
  productSnapshot(): Promise<{ runtimes: { id: string; backend: string; label: string; program: string; runtime_dir: string | null; ownership: string }[] }>;
}

async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<Locator> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/engines`);
  await ready(page);
  await expect(page.locator('[data-row]').first()).toBeVisible();
  // The one button of the page's head, whatever the language.
  await page.getByRole('heading', { level: 1 }).locator('xpath=ancestor::div[2]').getByRole('button').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  return dialog;
}

/** What the native picker answers in the fixture from now on: a path, or `null` for a cancelled dialog. */
function answerPicker(page: Page, path: string | null): Promise<void> {
  return page.evaluate((answer) => {
    const api = Reflect.get(window, 'ibFixture') as { pickPath: (kind: 'file' | 'folder') => Promise<string | null> };
    const asked = api.pickPath.bind(api);
    api.pickPath = (kind) => asked(kind).then(() => answer);
  }, path);
}

/** Picks the folder `path` the way a person does: the button, then the native picker's answer. */
async function pickFolder(page: Page, dialog: Locator, path: string): Promise<void> {
  await answerPicker(page, path);
  // The first button of the folder's group, whatever the language says on it.
  await dialog.getByRole('group').first().getByRole('button').first().click();
}

const adopt = (dialog: Locator): Locator => dialog.getByRole('button', { name: /^(Adopt|Übernehmen)$/ });

async function runtimes(page: Page): Promise<Awaited<ReturnType<Fixture['productSnapshot']>>['runtimes']> {
  return (await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot())).runtimes;
}

test.describe('a_folder_is_enough', () => {
  test('the program, its version and its folder are found, and the registration holds them', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await expect(dialog).toContainText('Folder of the engine');
    await expect(dialog).not.toContainText('a folder is not searched');
    await expect(dialog.getByLabel('Program')).toHaveCount(0);

    await pickFolder(page, dialog, '/opt/engines/llama.cpp');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/llama.cpp/build/bin/llama-server');
    await expect(dialog.getByLabel('Program')).toHaveAttribute('readonly', '');
    await expect(dialog.getByLabel('Version')).toHaveValue('b7001');
    await expect(dialog).toContainText('Detected from the installation. You can change it.');
    // The name starts as the engine's own name; the person may change it.
    await expect(dialog.getByLabel('Name')).toHaveValue('llama.cpp');
    await expect(dialog.getByRole('button', { name: 'Choose another folder' })).toBeVisible();
    await expect(dialog).toContainText('/opt/engines/llama.cpp');
    expect(await calls(page)).toContain('locate llama-cpp /opt/engines/llama.cpp');

    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([
      expect.objectContaining({
        id: 'llama-cpp-b7001',
        backend: 'llama-cpp',
        program: '/opt/engines/llama.cpp/build/bin/llama-server',
        runtime_dir: '/opt/engines/llama.cpp/build/bin',
        ownership: 'adopted',
      }),
    ]);
  });

  test('a Python engine keeps the folder it was picked in as its runtime directory', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^Strata$/ }).click();
    await pickFolder(page, dialog, '/opt/engines/strata');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/strata/.venv/bin/python');
    // S-07: the version comes from the checkout's build record, so the person need not know it.
    await expect(dialog.getByLabel('Version')).toHaveValue('0.1.44');
    await expect(dialog.getByLabel('Name')).toHaveValue('Strata');
    await expect(dialog).toContainText('Detected from the installation. You can change it.');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([
      expect.objectContaining({ id: 'strata-0.1.44', program: '/opt/engines/strata/.venv/bin/python', runtime_dir: '/opt/engines/strata' }),
    ]);
  });

  test('a cancelled folder picker changes nothing', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await answerPicker(page, null);
    await dialog.getByRole('button', { name: 'Choose folder' }).click();
    await expect.poll(() => calls(page)).toContain('pickPath folder');
    await expect(dialog.getByLabel('Program')).toHaveCount(0);
    await expect(dialog.getByRole('button', { name: 'Choose folder' })).toBeVisible();
    expect((await calls(page)).filter((call) => call.startsWith('locate '))).toEqual([]);
  });
});

test.describe('several_programs_are_a_short_list', () => {
  test('the first is chosen, each choice brings its own version, and an unread version may be typed', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/several');
    await expect(dialog).toContainText('Several server programs were found');
    const options = dialog.getByRole('radio');
    await expect(options).toHaveCount(3);
    await expect(options.nth(0)).toBeChecked();
    // The programs are shown below the folder, not by their long paths.
    await expect(options.nth(0)).toContainText('bin/llama-server');
    await expect(options.nth(0)).not.toContainText('/opt/engines/several');
    await expect(dialog.getByLabel('Version')).toHaveValue('b7001');

    await options.nth(1).click();
    await expect(dialog.getByLabel('Version')).toHaveValue('b6871');
    await options.nth(2).click();
    await expect(options.nth(2)).toBeChecked();
    await expect(dialog.getByLabel('Version')).toHaveValue('');
    await expect(dialog).toContainText('Version not found — you can type one');
    await expect(dialog).not.toContainText('Enter the version.');
    await dialog.getByLabel('Version').fill('b6000');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([
      expect.objectContaining({ id: 'llama-cpp-b6000', program: '/opt/engines/several/build/bin/Release/llama-server' }),
    ]);
  });
});

test.describe('none_says_which_file_was_expected', () => {
  test('an empty folder names the file, adopting asks for a folder, and another engine is looked for again', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/empty');
    await expect(dialog).toContainText('No llama.cpp server program in this folder. Expected a file named llama-server.');
    await expect(dialog.getByLabel('Program')).toHaveCount(0);
    await adopt(dialog).click();
    // With a folder chosen the warning under it says why; no red "choose the folder" beside it.
    await expect(dialog).toContainText('No llama.cpp server program in this folder. Expected a file named llama-server.');
    await expect(dialog).not.toContainText('Choose the folder of the engine.');
    expect(await runtimes(page)).toEqual([]);

    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^NInfer$/ }).click();
    await expect(dialog).toContainText('No NInfer server program in this folder. Expected a file named ninfer-serve.');
    expect(await calls(page)).toContain('locate ninfer /opt/engines/empty');

    // An engine that lives in a Python environment is not asked for a file called python.
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^Strata$/ }).click();
    await expect(dialog).toContainText('No Strata installation in this folder. Expected a Python environment (a .venv folder) with Strata installed.');
    await expect(dialog).not.toContainText('named python');
  });

  test('a folder that cannot be opened gives a sentence of its own, not the words of the system, and a good pick replaces it', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/missing');
    await expect(dialog).toContainText('The folder or file could not be opened. Is it still there, and may it be read? Details are in the logs.');
    // What the system said is for the log, not for the dialog.
    await expect(dialog).not.toContainText('os error');
    await expect(dialog).not.toContainText('cannot look at');
    await pickFolder(page, dialog, '/opt/engines/llama');
    await expect(dialog).not.toContainText('could not be opened');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
  });

  test('a pick that finds nothing does not leave the program of the pick before it', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/llama');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await pickFolder(page, dialog, '/opt/engines/empty');
    await expect(dialog.getByLabel('Program')).toHaveCount(0);
    await adopt(dialog).click();
    await expect(dialog).toContainText('No llama.cpp server program in this folder. Expected a file named llama-server.');
    await expect(dialog).not.toContainText('Choose the folder of the engine.');
    expect(await runtimes(page)).toEqual([]);
  });
});

test.describe('the_file_stays_possible', () => {
  test('one press chooses the program file itself, and its version is read too', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/empty');
    await answerPicker(page, '/opt/engines/custom/llama-server');
    await dialog.getByRole('button', { name: 'Choose the file instead' }).click();
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/custom/llama-server');
    await expect(dialog.getByLabel('Version')).toHaveValue('b7001');
    await expect(dialog).not.toContainText('No llama.cpp server program');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([
      expect.objectContaining({ program: '/opt/engines/custom/llama-server', runtime_dir: '/opt/engines/custom' }),
    ]);
  });

  test('a new pick reads the version of its own program, whatever was typed before', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/llama');
    await dialog.getByLabel('Version').fill('b1234');
    await expect(dialog.getByLabel('Version')).toHaveValue('b1234');
    // Picking again is choosing a program again: the version that belongs to it is read.
    await pickFolder(page, dialog, '/opt/engines/unread');
    await expect(dialog.getByLabel('Version')).toHaveValue('');
  });

  test('a shell that cannot look in a folder asks for the program file, with no word about a folder', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en&facts=off');
    await expect(dialog.getByRole('button', { name: 'Choose folder' })).toHaveCount(0);
    await expect(dialog).toContainText('The server program of the engine, with its full path.');
    await expect(dialog).not.toContainText('a folder is not searched');
    await expect(dialog.getByLabel('Program')).not.toHaveAttribute('readonly', '');
    await expect(dialog.getByLabel('Program')).not.toHaveAttribute('placeholder', /llama/);
    await dialog.getByLabel('Program').fill('/opt/engines/typed/llama-server');
    await dialog.getByLabel('Version').fill('b7002');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([expect.objectContaining({ id: 'llama-cpp-b7002', program: '/opt/engines/typed/llama-server' })]);
    expect((await calls(page)).filter((call) => call.startsWith('locate '))).toEqual([]);
  });
});

test.describe('engines_are_called_by_their_names', () => {
  test('the list says PolyStrata, never "Strata · polystrata", and an adoption of it carries that name', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await expect(page.getByRole('option')).toHaveText(['llama.cpp', 'Strata', 'PolyStrata', 'Edge0', 'Basalt', 'NInfer', 'vLLM', 'FreeToken']);
    await page.getByRole('option', { name: 'PolyStrata', exact: true }).click();
    await expect(dialog.getByRole('combobox', { name: 'Engine' })).toContainText('PolyStrata');
    await pickFolder(page, dialog, '/opt/engines/empty');
    await expect(dialog).toContainText('No PolyStrata installation in this folder.');
    await pickFolder(page, dialog, '/opt/engines/polystrata');
    await expect(dialog.getByLabel('Version')).toHaveValue('0.1.44');
    await expect(dialog.getByLabel('Name')).toHaveValue('PolyStrata');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([expect.objectContaining({ id: 'polystrata-0.1.44', backend: 'polystrata', label: 'PolyStrata' })]);
  });
});

test.describe('a_pick_that_does_not_take', () => {
  test('a cancelled folder picker keeps the program and the version of the pick before it', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/llama');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await dialog.getByLabel('Version').fill('b1234');

    await answerPicker(page, null);
    await dialog.getByRole('group').first().getByRole('button').first().click();
    await expect.poll(async () => (await calls(page)).filter((call) => call === 'pickPath folder').length).toBe(2);
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await expect(dialog.getByLabel('Version')).toHaveValue('b1234');
    await expect(dialog).toContainText('/opt/engines/llama');
    expect((await calls(page)).filter((call) => call.startsWith('locate '))).toEqual(['locate llama-cpp /opt/engines/llama']);
  });

  test('a cancelled file picker keeps the program and the version of the pick before it', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/llama');
    await dialog.getByLabel('Version').fill('b1234');

    await answerPicker(page, null);
    await dialog.getByRole('button', { name: 'Choose the file instead' }).click();
    await expect.poll(() => calls(page)).toContain('pickPath file');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await expect(dialog.getByLabel('Version')).toHaveValue('b1234');
    await expect(dialog).toContainText('/opt/engines/llama');
  });

  test('the answer of an earlier pick that comes late is dropped', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/slow');
    await expect(dialog).toContainText('Looking for the server program');
    // The second pick is answered at once; the first answers 400 ms after it was asked.
    await pickFolder(page, dialog, '/opt/engines/llama');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await expect(dialog.getByLabel('Version')).toHaveValue('b7001');
    // negative assertion: bounded observation window, longer than the slow folder's delay
    await page.waitForTimeout(800);
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await expect(dialog.getByLabel('Version')).toHaveValue('b7001');
    await expect(dialog).not.toContainText('Looking for the server program');
    await expect(dialog.getByRole('button', { name: 'Choose another folder' })).toBeVisible();
    await expect(dialog).toContainText('/opt/engines/llama');
  });
});

test.describe('every_engine_reads_its_version_and_none_needs_it_typed', () => {
  for (const [engine, option, folder, version, program] of [
    ['llama-cpp', /^llama\.cpp$/, '/opt/engines/llama', 'b7001', '/opt/engines/llama/build/bin/llama-server'],
    ['strata', /^Strata$/, '/opt/engines/strata', '0.1.44', '/opt/engines/strata/.venv/bin/python'],
    ['polystrata', /^PolyStrata$/, '/opt/engines/poly', '0.1.44', '/opt/engines/poly/.venv/bin/python'],
    ['ninfer', /^NInfer$/, '/opt/engines/ninfer', '0.3.1', '/opt/engines/ninfer/bin/ninfer-serve'],
    ['vllm', /^vLLM$/, '/opt/engines/vllm-env', '0.11.0', '/opt/engines/vllm-env/.venv/bin/vllm'],
    ['freetoken', /^FreeToken$/, '/opt/engines/freetoken', '0.1.3', '/opt/engines/freetoken/.venv/bin/python'],
  ] as const) {
    test(`${engine}: the folder fills in the program, the version and the name`, async ({ page }) => {
      const dialog = await open(page, 'scenario=empty&lang=en');
      await dialog.getByRole('combobox', { name: 'Engine' }).click();
      await page.getByRole('option', { name: option }).click();
      await pickFolder(page, dialog, folder);
      await expect(dialog.getByLabel('Program')).toHaveValue(program);
      await expect(dialog.getByLabel('Version')).toHaveValue(version);
      await expect(dialog).toContainText('Detected from the installation. You can change it.');
      await expect(dialog.getByLabel('Name')).not.toHaveValue('');
      await adopt(dialog).click();
      await expect(dialog).toHaveCount(0);
      expect(await runtimes(page)).toEqual([expect.objectContaining({ id: `${engine}-${version}`, backend: engine, version })]);
    });
  }

  test('a folder that states no version is still adopted, with the version unknown', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^NInfer$/ }).click();
    await pickFolder(page, dialog, '/opt/engines/unread');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/unread/bin/ninfer-serve');
    await expect(dialog.getByLabel('Version')).toHaveValue('');
    await expect(dialog).toContainText('Version not found — you can type one');
    await expect(dialog).not.toContainText('Enter the version');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([expect.objectContaining({ id: 'ninfer-unread', backend: 'ninfer', version: '', label: 'NInfer' })]);
  });

  test('a second adoption with no version never replaces the first', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^NInfer$/ }).click();
    await pickFolder(page, dialog, '/opt/engines/unread');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);

    await page.getByRole('heading', { level: 1 }).locator('xpath=ancestor::div[2]').getByRole('button').click();
    const second = page.getByRole('dialog');
    await second.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^NInfer$/ }).click();
    await pickFolder(page, second, '/opt/engines/busy');
    await adopt(second).click();
    await expect(second).toHaveCount(0);

    expect(await runtimes(page)).toEqual([
      expect.objectContaining({ id: 'ninfer-unread', program: '/opt/engines/unread/bin/ninfer-serve' }),
      expect.objectContaining({ id: 'ninfer-busy', program: '/opt/engines/busy/bin/ninfer-serve' }),
    ]);
  });

  test('the name follows the engine until the person types one', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await expect(dialog.getByLabel('Name')).toHaveValue('llama.cpp');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^vLLM$/ }).click();
    await expect(dialog.getByLabel('Name')).toHaveValue('vLLM');
    await dialog.getByLabel('Name').fill('My vLLM');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^FreeToken$/ }).click();
    await expect(dialog.getByLabel('Name')).toHaveValue('My vLLM');
  });

  test('a version that is typed must still be a name an id may carry', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/unread');
    await dialog.getByLabel('Version').fill('b 6000');
    await adopt(dialog).click();
    await expect(dialog).toContainText('Use letters, digits, dots, dashes and underscores only.');
    expect(await runtimes(page)).toEqual([]);
  });
});

test.describe('the_version_field_is_for_the_engine_it_belongs_to', () => {
  test('a Python engine whose version is not found says so, shows the version this release pins for the engine (S-06) and may still be adopted', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    const version = dialog.getByLabel('Version');
    await expect(version).toHaveAttribute('placeholder', 'b12977');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^Strata$/ }).click();
    // A llama.cpp build number is not the version of Strata: each engine shows the pin the engine facts state for it.
    await expect(version).toHaveAttribute('placeholder', '0.9.2');
    await pickFolder(page, dialog, '/opt/engines/unread');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/unread/.venv/bin/python');
    await expect(version).toHaveValue('');
    await expect(dialog).toContainText('Version not found — you can type one');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^vLLM$/ }).click();
    await expect(version).toHaveAttribute('placeholder', '0.34.0');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^NInfer$/ }).click();
    await expect(version).toHaveAttribute('placeholder', '0.7.0');
  });
});

test.describe('what_the_library_could_not_do_is_said', () => {
  test('a search that was cut after it found the program says what it found, and not to look elsewhere (S-05)', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^Strata$/ }).click();
    await pickFolder(page, dialog, '/opt/engines/cutfound');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/cutfound/.venv/bin/python');
    await expect(dialog).toContainText('Found .venv/bin/python. The rest of the folder was not searched.');
    await expect(dialog).not.toContainText('was not searched to the end');
    await expect(dialog).not.toContainText('Choose the engine\u2019s own folder');
  });

  test('a search that was cut, and a file that cannot be used, are not an empty folder', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/huge');
    await expect(dialog).toContainText('This folder is large and was not searched to the end. Choose the engine’s own folder.');
    await expect(dialog).not.toContainText('Expected a file named');
    await pickFolder(page, dialog, '/opt/engines/locked');
    await expect(dialog).toContainText('A file named llama-server is in this folder, but it cannot be used');
    await expect(dialog.getByLabel('Program')).toHaveCount(0);
  });

  test('while a model runs the version is not read, and the person is asked for it', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/busy');
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/busy/build/bin/llama-server');
    await expect(dialog.getByLabel('Version')).toHaveValue('');
    await expect(dialog).toContainText('A model is running, so the version was not read.');
    await dialog.getByLabel('Version').fill('b6000');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([expect.objectContaining({ id: 'llama-cpp-b6000' })]);
  });

  test('a picked file of another name is offered with no version, which the person may type', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await answerPicker(page, '/opt/tools/my-server');
    await dialog.getByRole('button', { name: 'Choose the file instead' }).click();
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/tools/my-server');
    await expect(dialog.getByLabel('Version')).toHaveValue('');
    await expect(dialog).toContainText('Version not found — you can type one');
  });

  test('a Python engine picked by its interpreter registers the folder that holds the environment', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await dialog.getByRole('combobox', { name: 'Engine' }).click();
    await page.getByRole('option', { name: /^Strata$/ }).click();
    await answerPicker(page, '/opt/engines/strata/.venv/bin/python');
    await dialog.getByRole('button', { name: 'Choose the file instead' }).click();
    await expect(dialog.getByLabel('Program')).toHaveValue('/opt/engines/strata/.venv/bin/python');
    await dialog.getByLabel('Version').fill('0.1.44');
    await adopt(dialog).click();
    await expect(dialog).toHaveCount(0);
    expect(await runtimes(page)).toEqual([expect.objectContaining({ program: '/opt/engines/strata/.venv/bin/python', runtime_dir: '/opt/engines/strata' })]);
  });
});

test.describe('the_folder_dialog_reads_in_both_languages_and_themes', () => {
  for (const theme of THEMES) {
    for (const lang of LANGS) {
      test(`has no overflow, no clipped text and no serious violation in ${theme} and ${lang}`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        const dialog = await open(page, `scenario=empty&lang=${lang}`, theme);
        await expect(dialog).toBeVisible();
        for (const [name, folder] of [
          ['idle', null],
          ['found', '/opt/engines/llama.cpp'],
          ['several', '/opt/engines/several'],
          ['none', '/opt/engines/empty'],
          ['cut', '/opt/engines/huge'],
          ['waiting', '/opt/engines/waiting'],
        ] as const) {
          if (folder !== null) await pickFolder(page, dialog, folder);
          await settled(page);
          expect(await overflow(page), name).toBeLessThanOrEqual(0);
          expect(await seriousViolations(page), name).toEqual([]);
          await page.screenshot({ path: shotPath('adopt-folder', 'adopt-folder', `${name}-${theme}-${lang}`) });
          if (theme === 'dark' && lang !== 'xx') {
            await page.setViewportSize({ width: 800, height: 520 });
            await settled(page);
            expect(await overflow(page), `${name} small`).toBeLessThanOrEqual(0);
            await page.setViewportSize({ width: 1440, height: 900 });
          }
        }
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }
});
