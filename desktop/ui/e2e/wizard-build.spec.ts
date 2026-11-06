import { expect, test, type Locator, type Page } from '@playwright/test';

import { THEMES } from '../src/api/fixtureOptions.ts';
import { chooseManually, ready, settled, shotPath, watch } from './helpers.ts';

// The self-test's findings S-05 to S-08 as a person meets them (ob1a). The engine step of the wizard
// and the install decision of the Engines screen say which build of llama.cpp gets installed, why, and
// what it weighs; the adopt dialog shows a version it read from a Python environment. The fixture PC
// has an NVIDIA card on Linux (`fixtureEngines.llamaPlan` mirrors `llama_build::choose`). Cards are
// found by their value, which no language changes. Pictures go to target/desktop-shots/ob1a/.

type Theme = (typeof THEMES)[number];

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();
const card = (page: Page, backend: string): Locator => page.locator(`[role="radio"][value="${backend}"]`);

async function openEngineStep(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/wizard`);
  await ready(page);
  await primary(page).click();
  await chooseManually(page);
  await expect(page.getByRole('radio').first()).toBeVisible();
}

test.describe('S-08 the card says which build gets installed, why, and what it weighs', () => {
  test('in English: the CUDA build for the NVIDIA card, with the size of that file', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await page.setViewportSize({ width: 1280, height: 1200 });
    await openEngineStep(page, 'scenario=empty&lang=en');
    await card(page, 'llama-cpp').click();
    const llama = card(page, 'llama-cpp');
    await expect(llama.locator('[data-build="cuda"]')).toHaveText('CUDA build');
    await expect(llama.locator('[data-build-why="llama-cpp"]')).toContainText(
      'Build CUDA, made for the NVIDIA graphics card of this PC. Its driver and the CUDA libraries on this PC fit it.',
    );
    // The real size of the file (163,957,335 bytes, shown as 156.4 MB), not the 30 MB of a placeholder and not the CPU file’s.
    await expect(llama).toContainText(/156\.4\sMB/);
    await expect(llama).not.toContainText('Uses the graphics card');
    await expect(llama).toContainText('Tested version');
    await expect(primary(page)).toHaveText('Install and continue');
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'wizard-llama-card', 'en') });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('in German', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 1200 });
    await openEngineStep(page, 'scenario=empty&lang=de');
    await card(page, 'llama-cpp').click();
    const llama = card(page, 'llama-cpp');
    await expect(llama.locator('[data-build="cuda"]')).toHaveText('CUDA-Variante');
    await expect(llama.locator('[data-build-why="llama-cpp"]')).toContainText(
      'Variante CUDA, gemacht für die NVIDIA-Grafikkarte dieses PCs. Treiber und CUDA-Bibliotheken auf diesem PC passen dazu.',
    );
    await expect(llama).toContainText(/156,4\sMB/);
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'wizard-llama-card', 'de') });
  });

  test('the Engines screen says it before anything is installed', async ({ page }) => {
    await page.goto('/?scenario=empty&lang=en&theme=dark#/engines');
    await ready(page);
    const row = page.locator('[data-row="missing:llama-cpp"]');
    await row.getByRole('button', { name: 'Install', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.locator('[data-plan-build="cuda"]')).toContainText('CUDA, made for the NVIDIA graphics card of this PC');
    await expect(dialog).toContainText('Download');
    await expect(dialog).toContainText(/156\.4\sMB/);
    await expect(dialog).toContainText('NVIDIA driver 580 or newer');
    await settled(page);
    await page.screenshot({ path: shotPath('ob1a', 'engines-plan-dialog', 'en') });
  });
});

/** What the native picker answers in the fixture from now on. */
function answerPicker(page: Page, path: string): Promise<void> {
  return page.evaluate((answer) => {
    const api = Reflect.get(window, 'ibFixture') as { pickPath: (kind: 'file' | 'folder') => Promise<string | null> };
    const asked = api.pickPath.bind(api);
    api.pickPath = (kind) => asked(kind).then(() => answer);
  }, path);
}

test.describe('S-05 to S-07 the adopt dialog with a Python engine', () => {
  for (const lang of ['en', 'de'] as const) {
    test(`a found Python engine brings its version and no misleading note in ${lang}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: 'dark' });
      await page.goto(`/?scenario=empty&lang=${lang}&theme=dark#/engines`);
      await ready(page);
      await page.getByRole('heading', { level: 1 }).locator('xpath=ancestor::div[2]').getByRole('button').click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('combobox').first().click();
      await page.getByRole('option', { name: /^Strata$/ }).click();
      await answerPicker(page, '/opt/engines/cutfound');
      await dialog.getByRole('group').first().getByRole('button').first().click();
      await expect(dialog.getByLabel(lang === 'en' ? 'Program' : 'Programm')).toHaveValue('/opt/engines/cutfound/.venv/bin/python');
      // S-07: the version was read from the environment.
      await expect(dialog.getByLabel('Version')).toHaveValue('0.1.44');
      await expect(dialog).toContainText(lang === 'en' ? 'Detected from the installation.' : 'Aus der Installation erkannt.');
      // S-05: it found the program and the folder is large: it says that, and not to choose another folder.
      await expect(dialog).toContainText(
        lang === 'en' ? 'Found .venv/bin/python. The rest of the folder was not searched.' : '.venv/bin/python gefunden. Der Rest des Ordners wurde nicht durchsucht.',
      );
      await expect(dialog).not.toContainText(lang === 'en' ? 'was not searched to the end' : 'nicht bis zum Ende');
      await settled(page);
      await page.screenshot({ path: shotPath('ob1a', 'adopt-python-found', lang) });
    });
  }

  test('S-06: the empty field shows the version this release pins for the engine', async ({ page }) => {
    await page.goto('/?scenario=empty&lang=en&theme=dark#/engines');
    await ready(page);
    await page.getByRole('heading', { level: 1 }).locator('xpath=ancestor::div[2]').getByRole('button').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('combobox').first().click();
    await page.getByRole('option', { name: /^Strata$/ }).click();
    await expect(dialog.getByLabel('Version')).toHaveAttribute('placeholder', '0.9.2');
  });
});
