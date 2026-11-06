import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, push, ready } from './helpers.ts';

// The adopt dialog while the background service is not settled (a look that answers `waiting`), and the
// file the library left out: the look runs again by itself when what the window knows about the service
// changes, a hint that wraps to several lines keeps the Version and Name inputs on one line, and a refused
// file is named. The fixture answers by the last part of the path (`fixtureEngines.ts`): `waiting` is a
// folder searched before the service settled, `python3` the system's interpreter picked as a file.

async function open(page: Page, query: string): Promise<Locator> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/engines`);
  await ready(page);
  await expect(page.locator('[data-row]').first()).toBeVisible();
  await page.getByRole('heading', { level: 1 }).locator('xpath=ancestor::div[2]').getByRole('button').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  return dialog;
}

function answerPicker(page: Page, path: string): Promise<void> {
  return page.evaluate((answer) => {
    const api = Reflect.get(window, 'ibFixture') as { pickPath: (kind: 'file' | 'folder') => Promise<string | null> };
    const asked = api.pickPath.bind(api);
    api.pickPath = (kind) => asked(kind).then(() => answer);
  }, path);
}

async function pickFolder(page: Page, dialog: Locator, path: string): Promise<void> {
  await answerPicker(page, path);
  await dialog.getByRole('group').first().getByRole('button').first().click();
}

/** The first look of `/opt/engines/waiting` is held back for the service; the ones after it read the version. */
async function waitsOnce(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as {
      locate: { runtime: (backend: string, path: string) => Promise<{ version_held: string | null; candidates: { version: string | null }[] }> };
    };
    const original = api.locate.runtime.bind(api.locate);
    let asked = 0;
    api.locate.runtime = async (backend, path) => {
      const found = await original(backend, path);
      asked += 1;
      if (path !== '/opt/engines/waiting' || asked === 1) return found;
      return { ...found, version_held: null, candidates: found.candidates.map((candidate) => ({ ...candidate, version: 'b7001' })) };
    };
  });
}

const looks = async (page: Page): Promise<number> => (await calls(page)).filter((call) => call === 'locate llama-cpp /opt/engines/waiting').length;

test.describe('a_look_held_for_the_service_runs_again', () => {
  test('the version is read once the window knows the service differently, and the chosen program stays', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await waitsOnce(page);
    await pickFolder(page, dialog, '/opt/engines/waiting');
    await expect(dialog).toContainText('Waiting for the background service, so the version was not read.');
    await expect(dialog.getByLabel('Version')).toHaveValue('');
    const program = await dialog.getByLabel('Program').inputValue();
    expect(await looks(page)).toBe(1);

    await push(page, { kind: 'connection', state: 'lost' });

    await expect(dialog.getByLabel('Version')).toHaveValue('b7001');
    await expect(dialog).toContainText('Detected from the installation. You can change it.');
    await expect(dialog).not.toContainText('Waiting for the background service');
    await expect(dialog.getByLabel('Program')).toHaveValue(program);
    expect(await looks(page)).toBe(2);

    // Nothing is held any more: another change of the service does not look again.
    await push(page, { kind: 'connection', state: 'connected' });
    await page.waitForTimeout(300);
    expect(await looks(page)).toBe(2);
  });

  test('a version the person typed while the service was not settled is kept', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await waitsOnce(page);
    await pickFolder(page, dialog, '/opt/engines/waiting');
    await expect(dialog).toContainText('Waiting for the background service');
    await dialog.getByLabel('Version').fill('b9999');

    await push(page, { kind: 'connection', state: 'lost' });

    await expect.poll(() => looks(page)).toBe(2);
    await expect(dialog.getByLabel('Version')).toHaveValue('b9999');
  });

  test('a look that was not held back is not repeated when the service changes', async ({ page }) => {
    const dialog = await open(page, 'scenario=empty&lang=en');
    await pickFolder(page, dialog, '/opt/engines/llama.cpp');
    await expect(dialog.getByLabel('Version')).toHaveValue('b7001');

    await push(page, { kind: 'connection', state: 'lost' });
    await page.waitForTimeout(300);

    expect((await calls(page)).filter((call) => call === 'locate llama-cpp /opt/engines/llama.cpp')).toHaveLength(1);
  });
});

test.describe('the_hint_under_version_never_pushes_one_input_down', () => {
  for (const lang of ['en', 'de', 'xx'] as const) {
    test(`Version and Name are on one line when the hint wraps in ${lang}`, async ({ page }) => {
      const dialog = await open(page, `scenario=empty&lang=${lang}`);
      await pickFolder(page, dialog, '/opt/engines/waiting');
      const inputs = dialog.locator('input:not([readonly])');
      await expect(inputs).toHaveCount(2);
      const version = await inputs.nth(0).boundingBox();
      const name = await inputs.nth(1).boundingBox();
      expect(version).not.toBeNull();
      expect(name).not.toBeNull();
      expect(Math.abs((version?.y ?? 0) - (name?.y ?? 99))).toBeLessThan(1);
    });

    test(`they stay on one line with a message under Version in ${lang}`, async ({ page }) => {
      const dialog = await open(page, `scenario=empty&lang=${lang}`);
      await pickFolder(page, dialog, '/opt/engines/waiting');
      const inputs = dialog.locator('input:not([readonly])');
      await expect(inputs).toHaveCount(2);
      await inputs.nth(0).fill('not a version!');
      await dialog.locator('button[type="submit"]').click();
      await expect(dialog.locator('[aria-invalid="true"]')).toHaveCount(1);
      const version = await inputs.nth(0).boundingBox();
      const name = await inputs.nth(1).boundingBox();
      expect(Math.abs((version?.y ?? 0) - (name?.y ?? 99))).toBeLessThan(1);
    });
  }
});

test.describe('a_refused_file_is_named', () => {
  for (const lang of ['en', 'de'] as const) {
    test(`the system interpreter picked for Strata shows its path and the reason in ${lang}`, async ({ page }) => {
      const dialog = await open(page, `scenario=empty&lang=${lang}`);
      await dialog.getByRole('combobox').first().click();
      await page.getByRole('option', { name: /^Strata$/ }).click();
      await answerPicker(page, '/usr/bin/python3');
      await dialog.getByRole('button', { name: lang === 'en' ? 'Choose the file instead' : 'Stattdessen die Datei wählen' }).click();

      await expect(dialog.getByText('/usr/bin/python3')).toBeVisible();
      await expect(dialog).toContainText(
        lang === 'en'
          ? 'This program is not in an environment of its own. Choose the folder of the environment or the program file in it.'
          : 'Dieses Programm liegt nicht in einer eigenen Umgebung. Den Ordner der Umgebung wählen oder die Programmdatei darin.',
      );
    });
  }
});
