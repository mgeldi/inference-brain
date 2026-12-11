import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Engines screen: structure is asserted, screenshots go to target/desktop-shots/engines/ for the
// visual protocol (`pnpm compare engines ready dark`):
//   engines-ready-<theme>-<lang>.png   the state of the mockup: Windows, vLLM chosen, offers on
//   engines-linux-<theme>-<lang>.png   what Linux opens with: the build that needs repair chosen, offers off
// each at 1440 x 900, with `-small` (800 x 520), `-zoom200` (a 720 x 450 window at 2x) and the pseudo-locale
// `xx`; `engines-notel-...` is vLLM that runs and reports no speed, `engines-empty-...` the machine with nothing.

type Theme = (typeof THEMES)[number];

/** Opens the Engines page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/engines`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('[data-row]').first()).toBeVisible();
}

const row = (page: Page, key: string): Locator => page.locator(`[data-row="${key}"]`);
/** The one switch of the page: whether newer, untested versions are offered. */
const offers = (page: Page, lang: string): Locator =>
  lang === 'xx' ? page.getByRole('switch') : page.getByRole('switch', { name: lang === 'de' ? 'Ungetestete Versionen anbieten' : 'Offer untested versions' });
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
const dialog = (page: Page): Locator => page.getByRole('dialog');
/** The head of the page: the title with its line of facts, and the one button beside them. */
const head = (page: Page): Locator => page.getByRole('heading', { level: 1 }).locator('xpath=ancestor::div[2]');

/** What the native picker answers in the fixture from now on: a path, or `null` for a cancelled dialog. */
function answerPicker(page: Page, path: string | null): Promise<void> {
  return page.evaluate((answer) => {
    const api = Reflect.get(window, 'ibFixture') as { pickPath: (kind: 'file' | 'folder') => Promise<string | null> };
    const asked = api.pickPath.bind(api);
    api.pickPath = (kind) => asked(kind).then(() => answer);
  }, path);
}

/** The state of the mockup: Windows, the vLLM row chosen, the offers on. */
async function mockupState(page: Page, lang: string, theme: Theme): Promise<void> {
  await open(page, `scenario=ready&lang=${lang}&platform=windows&legacywsl=1`, theme);
  await row(page, 'missing:vllm').getByRole('button').first().click();
  await offers(page, lang).click();
  await expect(offers(page, lang)).toBeChecked();
  await settled(page);
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the mockup state in ${theme} and ${lang}: no overflow, no clipped action, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await mockupState(page, lang, theme);
      await expect(row(page, 'missing:polystrata')).toBeVisible();
      await expect(row(page, 'missing:ninfer')).toBeVisible();
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('engines', 'engines', `ready-${theme}-${lang}`) });

      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('engines', 'engines', `ready-${theme}-${lang}-small`) });

      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test(`what Linux opens with in ${theme} and ${lang}: no overflow at 1440, 1280 and 1000, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=ready&lang=${lang}`, theme);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath('engines', 'engines', `linux-${theme}-${lang}`) });

      for (const [width, height, name] of [
        [1280, 800, 'regular'],
        [1000, 700, 'medium'],
      ] as const) {
        await page.setViewportSize({ width, height });
        await settled(page);
        expect(await overflow(page), `${String(width)} px`).toBeLessThanOrEqual(0);
        await page.screenshot({ path: shotPath('engines', 'engines', `linux-${theme}-${lang}-${name}`) });
      }
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('vLLM that runs and reports no speed, and the machine with nothing set up, are clean in both themes', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  for (const theme of THEMES) {
    for (const scenario of ['notel', 'empty'] as const) {
      await open(page, `scenario=${scenario}&lang=en`, theme);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page), `${scenario} ${theme}`).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath('engines', 'engines', `${scenario}-${theme}-en`) });
    }
  }
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

test.describe('the strip shows the eight engines at a glance', () => {
  const strip = (page: Page): Locator => page.getByRole('list', { name: 'Engines at a glance' });

  test('says each engine in one word, and a tile selects its row', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await expect(strip(page).getByRole('button')).toHaveCount(8);
    await expect(strip(page).locator('[data-family="vllm"]')).toContainText('Not installed');
    await expect(strip(page).locator('[data-family="llama"]')).toContainText('One build needs repair');
    await strip(page).locator('[data-family="vllm"]').click();
    await expect(strip(page).locator('[data-family="vllm"]')).toHaveAttribute('aria-pressed', 'true');
    await expect(strip(page).locator('[data-family="llama"]')).toHaveAttribute('aria-pressed', 'false');
    await expect(page.locator('#engine-card-title')).toContainText('vLLM');
  });

  test('says "Not installed" eight times on a machine with nothing, and is hidden in a low window', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await expect(strip(page).getByText('Not installed')).toHaveCount(8);
    await page.setViewportSize({ width: 800, height: 520 });
    await settled(page);
    await expect(strip(page)).toBeHidden();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });

  for (const lang of ['de', 'xx'] as const) {
    test(`fits one and the same row of tiles at 1280 and wraps below, in ${lang}`, async ({ page }) => {
      await open(page, `scenario=ready&lang=${lang}`);
      for (const [width, height] of [[1280, 800], [1000, 800], [600, 800]] as const) {
        await page.setViewportSize({ width, height });
        await settled(page);
        expect(await overflow(page), String(width)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
      }
    });
  }
});

test.describe('a 720 x 450 window at 2x (a 1440 x 900 window at 200 % zoom)', () => {
  test.use({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2 });

  test('does not overflow and stays readable', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&platform=windows&legacywsl=1');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shotPath('engines', 'engines', 'ready-dark-en-zoom200') });
  });
});

test.describe('pinned_version_is_the_default_and_newer_is_opt_in', () => {
  test('the offers are off until they are turned on, and nothing is installed by an offer', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const upstream = row(page, 'llama-cpp-b12977');
    await expect(offers(page, 'en')).not.toBeChecked();
    await expect(upstream).toContainText('Tested, pinned');
    await expect(upstream).not.toContainText('newer, untested');
    await expect(page.getByText(/update(s)? available/)).toHaveCount(0);

    await offers(page, 'en').click();
    await expect(upstream).toContainText('b6912 newer, untested');
    await expect(page.getByText('1 update available')).toBeVisible();
    expect(await calls(page)).toContain('engines.setOffers true');
    expect(await calls(page)).not.toContain('dispatch install_runtime');

    // Pressing Update asks first, says it was not tried, and installs nothing until it is confirmed.
    await upstream.getByRole('button', { name: 'Update', exact: true }).click();
    await expect(dialog(page)).toBeVisible();
    await expect(dialog(page)).toContainText('Update llama.cpp to b6912');
    await expect(dialog(page)).toContainText('not tested');
    await expect(dialog(page)).toContainText('was not tried with Inference Brain');
    await dialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await calls(page)).not.toContain('dispatch install_runtime');

    await offers(page, 'en').click();
    await expect(upstream).not.toContainText('newer, untested');
  });

  test('an update that is confirmed installs the version, keeps the old one for a roll back, and says so', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await offers(page, 'en').click();
    const upstream = row(page, 'llama-cpp-b12977');
    await upstream.getByRole('button', { name: 'Update', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Update', exact: true }).click();
    await expect(upstream).toContainText('Downloading');
    await expect(upstream.getByRole('progressbar')).toBeVisible();
    await expect(toasts(page)).toContainText('llama.cpp b6912 is installed', { timeout: 10_000 });
    await expect(upstream).toContainText('b6912');
    await upstream.getByRole('button', { name: /More actions/ }).click();
    await expect(page.getByRole('menuitem', { name: 'Roll back to b12977' })).toBeEnabled();
  });
});

test.describe('untested_build_is_labelled_in_words_not_only_colour', () => {
  for (const lang of ['en', 'de'] as const) {
    test(`says Untested in ${lang} and holds the test back with its reason`, async ({ page }) => {
      await open(page, `scenario=ready&lang=${lang}`);
      const own = row(page, 'llama-cpp-mtp-fix');
      await expect(own).toContainText(lang === 'en' ? 'Untested' : 'Ungetestet');
      await expect(own).toContainText(lang === 'en' ? 'Not tried with Inference Brain' : 'Nicht mit Inference Brain erprobt');
      const test_ = own.getByRole('button', { name: lang === 'en' ? 'Test' : 'Testen', exact: true });
      await expect(test_).toHaveAttribute('aria-disabled', 'true');
      await test_.focus();
      await expect(page.getByRole('tooltip')).toContainText(lang === 'en' ? 'not built into this version' : 'noch nicht eingebaut');
      // The other builds are tested, in the same words.
      await expect(row(page, 'llama-cpp-tq-0.3.1')).toContainText(lang === 'en' ? 'Tested' : 'Getestet');
      await expect(row(page, 'llama-cpp-tq-0.3.1')).not.toContainText(lang === 'en' ? 'Untested' : 'Ungetestet');
    });
  }
});

test.describe('install_job_shows_progress_and_can_be_cancelled', () => {
  test('Windows installs PolyStrata alongside Strata and offers the portable NInfer build', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en&platform=windows');
    await expect(row(page, 'missing:strata').getByRole('button', { name: 'Install', exact: true })).toBeVisible();
    for (const backend of ['llama-cpp', 'freetoken', 'vllm']) {
      await expect(row(page, `missing:${backend}`).getByRole('button', { name: 'Install', exact: true })).toBeVisible();
    }
    const polystrata = row(page, 'missing:polystrata');
    await polystrata.getByRole('button').first().click();
    await expect(page.getByRole('heading', { name: 'Set up PolyStrata', level: 2 })).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('engines', 'engines', 'windows-polystrata-install') });
    await polystrata.getByRole('button', { name: 'Install', exact: true }).click();
    await expect(dialog(page)).toContainText('Install PolyStrata 0.2.20-poly.13');
    await dialog(page).getByRole('button', { name: 'Install', exact: true }).click();
    await expect(toasts(page)).toContainText('PolyStrata', { timeout: 12_000 });
    await expect(row(page, 'polystrata-0.2.20-poly.13')).toBeVisible();
    await expect(row(page, 'missing:strata')).toBeVisible();
    await row(page, 'missing:ninfer').getByRole('button', { name: 'Install', exact: true }).click();
    await expect(dialog(page)).toContainText('Install NInfer 0.9.1');
  });

  test('shows the stage, the percent and the size as text, and cancelling stops it', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const vllm = row(page, 'missing:vllm');
    await expect(vllm).toContainText('2 models are waiting');
    await vllm.getByRole('button', { name: 'Install', exact: true }).click();
    await expect(dialog(page)).toContainText('Install vLLM 0.34.0');
    await expect(dialog(page)).toContainText('Contacts the Python package index');
    await dialog(page).getByRole('button', { name: 'Install', exact: true }).click();
    await expect(dialog(page)).toHaveCount(0);

    await expect(vllm).toContainText('Downloading');
    await expect(vllm.getByRole('progressbar')).toBeVisible();
    await expect(vllm).toContainText('%');
    expect(await calls(page)).toContain('dispatch install_runtime');
    await vllm.getByRole('button', { name: 'Cancel' }).click();

    await expect(toasts(page)).toContainText('Install of vLLM cancelled');
    await expect(vllm.getByRole('progressbar')).toHaveCount(0);
    await expect(vllm).toContainText('Not installed');
    await expect(vllm.getByRole('button', { name: 'Install', exact: true })).toBeVisible();
    expect(await calls(page)).toContain('cancelJob');
  });

  test('an install that is let run ends with the build in the list, a toast and the headline counted again', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await expect(page.getByText('vLLM missing')).toBeVisible();
    await row(page, 'missing:vllm').getByRole('button', { name: 'Install', exact: true }).click();
    await dialog(page).getByRole('button', { name: 'Install', exact: true }).click();
    await expect(toasts(page)).toContainText('vLLM 0.34.0 is installed', { timeout: 10_000 });
    await expect(toasts(page)).toContainText('No model was loaded.');
    await expect(page.getByText('vLLM missing')).toHaveCount(0);
    await expect(row(page, 'vllm-0.34.0')).toContainText('Tested, pinned');
    // UI8's fixture adds the configured turboquant fork (ready); the new b11574 is program-missing
    // and not counted. Seven were ready before, plus vLLM, plus the fork.
    await expect(page.getByText('9 builds ready')).toBeVisible();
  });

  test('an engine Linux builds from source offers the install, and adoption stays beside it', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    const ninfer = row(page, 'missing:ninfer');
    await expect(ninfer.getByRole('button', { name: 'Install', exact: true })).toBeVisible();
    await expect(ninfer).not.toContainText('Cannot be installed automatically');
    await ninfer.getByRole('button').first().click();
    await page.getByRole('button', { name: 'Adopt existing…' }).click();
    await expect(dialog(page)).toContainText('Adopt an existing installation');
    await expect(dialog(page).getByRole('combobox', { name: 'Engine' })).toContainText('NInfer');
  });
});

test.describe('the head offers no second way to install', () => {
  for (const lang of ['en', 'de'] as const) {
    test(`has only the adopt button, and installing stays with the rows in ${lang}`, async ({ page }) => {
      await open(page, `scenario=ready&lang=${lang}`);
      await expect(head(page).getByRole('button')).toHaveCount(1);
      await expect(head(page).getByRole('button')).toHaveText(lang === 'en' ? 'Adopt existing' : 'Vorhandene übernehmen');
      await expect(page.getByRole('button', { name: /Install engine|Engine installieren/ })).toHaveCount(0);
      await expect(page.getByRole('menuitem')).toHaveCount(0);
      await expect(row(page, 'missing:vllm').getByRole('button', { name: lang === 'en' ? 'Install' : 'Installieren', exact: true })).toBeVisible();
    });
  }
});

test.describe('adopt_is_read_only_and_says_nothing_is_copied', () => {
  test('says so before it asks, checks what is entered, and adopts only the record', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Adopt existing' }).click();
    await expect(dialog(page)).toContainText('Nothing is copied, moved or changed');
    await expect(dialog(page)).toContainText('Nothing is copied or moved');
    await expect(dialog(page)).toContainText('never deletes them');

    await dialog(page).getByRole('button', { name: 'Adopt', exact: true }).click();
    await expect(dialog(page)).toContainText('Choose the folder of the engine.');
    // The version is no obstacle: it is found, or typed, or left unknown.
    await expect(dialog(page)).not.toContainText('Enter the version');

    // The engine's folder is chosen; the program and its version are found, and can be changed.
    await answerPicker(page, '/opt/engines/llama');
    await dialog(page).getByRole('button', { name: 'Choose folder' }).click();
    await expect(dialog(page).getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await expect(dialog(page).getByLabel('Version')).toHaveValue('b7001');
    await dialog(page).getByLabel('Version').fill('b7000');
    await dialog(page).getByLabel('Name').fill('My build');
    await dialog(page).getByRole('button', { name: 'Adopt', exact: true }).click();
    await expect(dialog(page)).toHaveCount(0);

    await expect(toasts(page)).toContainText('My build b7000 is adopted');
    await expect(row(page, 'llama-cpp-b7000')).toContainText('adopted');
    const made = await calls(page);
    expect(made).toContain('dispatch adopt_runtime');
    expect(made).not.toContain('dispatch install_runtime');
    // An adopted build is never changed: no update, no roll back, and its files are not deleted.
    await row(page, 'llama-cpp-b7000').getByRole('button', { name: /More actions/ }).click();
    await expect(page.getByRole('menuitem', { name: 'Reinstall the tested version' })).toHaveCount(0);
    await page.getByRole('menuitem', { name: 'Remove…' }).click();
    await expect(dialog(page)).toContainText('The files stay where they are');
    await expect(dialog(page).getByRole('checkbox')).toHaveCount(0);
  });

  test('the folder and the file are chosen with the native picker; a cancelled picker changes nothing', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Adopt existing' }).click();
    await expect(dialog(page)).toContainText('Choose the folder the engine is in');

    await answerPicker(page, null);
    await dialog(page).getByRole('button', { name: 'Choose folder' }).click();
    await expect.poll(() => calls(page)).toContain('pickPath folder');
    await expect(dialog(page).getByLabel('Program')).toHaveCount(0);

    // What was chosen survives a picker that is closed without a choice, the folder's and the file's.
    await answerPicker(page, '/opt/engines/llama');
    await dialog(page).getByRole('button', { name: 'Choose folder' }).click();
    await expect(dialog(page).getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await dialog(page).getByLabel('Version').fill('b1234');
    await answerPicker(page, null);
    await dialog(page).getByRole('button', { name: 'Choose another folder' }).click();
    await dialog(page).getByRole('button', { name: 'Choose the file instead' }).click();
    await expect(dialog(page).getByLabel('Program')).toHaveValue('/opt/engines/llama/build/bin/llama-server');
    await expect(dialog(page).getByLabel('Version')).toHaveValue('b1234');

    await answerPicker(page, '/opt/engines/llama-b7001/llama-server');
    await dialog(page).getByRole('button', { name: 'Choose the file instead' }).click();
    await expect.poll(() => calls(page)).toContain('pickPath file');
    await expect(dialog(page).getByLabel('Program')).toHaveValue('/opt/engines/llama-b7001/llama-server');
    await dialog(page).getByRole('button', { name: 'Adopt', exact: true }).click();
    await expect(toasts(page)).toContainText('llama.cpp b7001 is adopted');
    expect(await calls(page)).toContain('dispatch adopt_runtime');
  });

  test('the adopt dialog has no overflow and no serious violation, in both themes and every language', async ({ page }) => {
    for (const theme of THEMES) {
      for (const lang of LANGS) {
        await open(page, `scenario=ready&lang=${lang}`, theme);
        await head(page).getByRole('button').click();
        await expect(dialog(page)).toBeVisible();
        await settled(page);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        await page.screenshot({ path: shotPath('engines', 'engines', `adopt-${theme}-${lang}`) });
        if (theme === 'dark') {
          await page.setViewportSize({ width: 800, height: 520 });
          await settled(page);
          expect(await overflow(page)).toBeLessThanOrEqual(0);
          await page.screenshot({ path: shotPath('engines', 'engines', `adopt-${theme}-${lang}-small`) });
          await page.setViewportSize({ width: 1440, height: 900 });
        }
      }
    }
  });

  test('shows the words of a refusal in the dialog and keeps what was chosen', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Adopt existing' }).click();
    await answerPicker(page, '/opt/engines/gone');
    await dialog(page).getByRole('button', { name: 'Choose folder' }).click();
    await expect(dialog(page).getByLabel('Program')).toHaveValue('/opt/engines/gone/build/bin/llama-server');
    await dialog(page).getByRole('button', { name: 'Adopt', exact: true }).click();
    await expect(dialog(page)).toContainText('Could not adopt it: runtime executable /opt/engines/gone/build/bin/llama-server does not exist');
    await expect(dialog(page).getByLabel('Program')).toHaveValue('/opt/engines/gone/build/bin/llama-server');
  });
});

test.describe('no_speed_reporting_reason_is_shown_for_vllm', () => {
  for (const lang of ['en', 'de'] as const) {
    test(`says it in the row and gives the whole reason in the panel in ${lang}`, async ({ page }) => {
      await open(page, `scenario=notel&lang=${lang}`);
      const vllm = row(page, 'vllm-0.34.0');
      const short = lang === 'en' ? 'Reports no speed; the gateway counts requests' : 'Meldet kein Tempo; nur die Anfragen werden gezählt';
      // The line's tooltip is the window's own sentence, in the window's language.
      await expect(vllm.getByTitle(lang === 'en' ? /does not read this engine/ : /Gezählt werden nur die Anfragen/)).toHaveCount(1);
      await expect(vllm).toContainText(short);
      // An engine that does report speed says nothing of the kind.
      await expect(row(page, 'llama-cpp-b12977')).not.toContainText(lang === 'en' ? 'Reports no speed' : 'Meldet kein Tempo');
      await vllm.getByRole('button').first().click();
      const whole = lang === 'en' ? "does not read this engine's request figures yet" : 'liest die Anfragezahlen dieser Engine noch nicht';
      await expect(page.getByRole('main')).toContainText(whole);
    });
  }
});

test.describe('guided_manual_steps_only_on_windows', () => {
  test('on Windows vLLM has four steps, the detected ones ticked, a command to copy and a check that is held back', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&platform=windows&legacywsl=1');
    const vllm = row(page, 'missing:vllm');
    await expect(vllm).toContainText('On Windows only in WSL2');
    await vllm.getByRole('button', { name: 'Set up', exact: true }).click();
    const steps = page.getByRole('main').getByRole('list').last();
    await expect(page.getByRole('heading', { name: 'Set up vLLM', level: 2 })).toBeVisible();
    await expect(page.getByText('Guided, step 3 of 4')).toBeVisible();
    await expect(steps.getByRole('listitem')).toHaveCount(4);
    await expect(steps.getByRole('img', { name: 'done' })).toHaveCount(2);
    await expect(steps).toContainText('Found: WSL 2.6 with Ubuntu 24.04');
    await expect(steps).toContainText('pip install vllm==0.34.0');
    await expect(steps).toContainText('0.34.0 is the tested version.');
    await expect(steps.getByRole('button', { name: 'Check now' })).toHaveAttribute('aria-disabled', 'true');
    await expect(steps.getByRole('button', { name: 'Copy command' })).toBeVisible();
    // No install is offered for it: there is no recipe.
    await expect(vllm.getByRole('button', { name: 'Install', exact: true })).toHaveCount(0);
  });

  test('on Linux vLLM is installed by Inference Brain and there are no steps', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const vllm = row(page, 'missing:vllm');
    await expect(vllm).not.toContainText('WSL2');
    await vllm.getByRole('button').first().click();
    await expect(page.getByRole('heading', { name: 'Set up vLLM', level: 2 })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Install the tested version' })).toBeVisible();
    await expect(page.getByText('Guided, step')).toHaveCount(0);
    await expect(page.getByText('Check and adopt')).toHaveCount(0);
  });
});

test.describe('action_labels_do_not_truncate_in_de', () => {
  test('every button of a row shows its whole label inside its cell, at 1440 and at 1280', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de&platform=windows');
    await offers(page, 'de').click();
    for (const [width, height] of [
      [1440, 900],
      [1280, 800],
    ] as const) {
      await page.setViewportSize({ width, height });
      await settled(page);
      const labels = await page.locator('[data-row] button').evaluateAll((buttons) =>
        buttons
          .filter((button) => button.textContent.trim() !== '')
          .map((button) => {
            const box = button.getBoundingClientRect();
            const cell = button.closest('td')?.getBoundingClientRect();
            return {
              text: button.textContent.trim(),
              clipped: button.scrollWidth > button.clientWidth + 1,
              outside: cell === undefined ? false : box.right > cell.right + 1 || box.left < cell.left - 1,
              ellipsis: getComputedStyle(button).textOverflow === 'ellipsis' && button.scrollWidth > button.clientWidth,
            };
          }),
      );
      const actions = labels.filter((label) => ['Aktualisieren', 'Reparieren', 'Installieren', 'Testen', 'Abbrechen'].includes(label.text));
      expect(actions.map((label) => label.text), `${String(width)} px`).toEqual(expect.arrayContaining(['Aktualisieren', 'Reparieren', 'Installieren']));
      expect(actions.filter((label) => label.clipped || label.outside || label.ellipsis), `${String(width)} px`).toEqual([]);
    }
  });
});

test.describe('the other actions', () => {
  test('rolling back goes through the product action and tells the version it is back to', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'llama-cpp-b12977').getByRole('button', { name: /More actions/ }).click();
    await page.getByRole('menuitem', { name: 'Roll back to b6702' }).click();
    await expect(toasts(page)).toContainText('llama.cpp is back to b6702');
    await expect(row(page, 'llama-cpp-b12977')).toContainText('b6702');
    expect(await calls(page)).toContain('dispatch rollback_runtime');
  });

  test('a build a model runs on cannot be removed, and says why in the menu', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'llama-cpp-b12977').getByRole('button', { name: /More actions/ }).click();
    const remove = page.getByRole('menuitem', { name: /Remove…/ });
    await expect(remove).toHaveAttribute('aria-disabled', 'true');
    await expect(remove).toContainText('3 models use it');
  });

  test('removing a build that nothing uses asks first and takes it out of the list', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const turbo = row(page, 'llama-cpp-tq-0.3.1');
    await turbo.getByRole('button', { name: /More actions/ }).click();
    await page.getByRole('menuitem', { name: /Remove…/ }).click();
    await expect(dialog(page)).toContainText('Remove llama.cpp turboquant tq-0.3.1?');
    await expect(dialog(page).getByRole('checkbox', { name: 'Also delete its files' })).toBeChecked();
    expect(await calls(page)).not.toContain('dispatch remove_runtime');
    await dialog(page).getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(turbo).toHaveCount(0);
    await expect(toasts(page)).toContainText('turboquant tq-0.3.1 is removed');
  });

  test('a build that needs repair says why, and the panel opens on it', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const gsq = row(page, 'ninfer-0.7.0-gsq');
    await expect(gsq).toContainText('CUDA toolkit 13.0 is missing');
    // UI8's fixture added a llama.cpp build whose program is gone; open this row's panel on purpose.
    await gsq.click();
    await expect(page.getByRole('heading', { name: /NInfer GSQ-RCO/ })).toBeVisible();
    await expect(page.getByRole('main')).toContainText('Needs repair.');
    await gsq.getByRole('button', { name: 'Repair', exact: true }).click();
    // An adopted build is never changed, so repair opens its panel and does not install over it.
    expect(await calls(page)).not.toContain('dispatch install_runtime');
  });

  test('says what it cannot tell when the daemon has no facts: no offers, and the switch held back', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&facts=off');
    await expect(offers(page, 'en')).toBeDisabled();
    await expect(page.getByText('That check is not part of this version.')).toBeVisible();
    // Without the daemon's reading, a build is not called tested, and nothing is offered.
    await expect(row(page, 'llama-cpp-b12977')).toContainText('Installed by Inference Brain');
    await expect(row(page, 'llama-cpp-mtp-fix')).toContainText('Adopted, not changed');
    await expect(page.getByText('Tested, pinned')).toHaveCount(0);
    await expect(page.getByText(/update(s)? available/)).toHaveCount(0);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('engines', 'engines', 'nofacts-dark-en') });
  });
});

test.describe('keyboard', () => {
  test('a row opens with Enter, the install dialog traps the focus and gives it back', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const name = row(page, 'missing:vllm').getByRole('button').first();
    await name.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('heading', { name: 'Set up vLLM', level: 2 })).toBeVisible();
    await row(page, 'missing:vllm').getByRole('button', { name: 'Install', exact: true }).focus();
    await page.keyboard.press('Enter');
    await expect(dialog(page)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toHaveCount(0);
    await expect(row(page, 'missing:vllm').getByRole('button').first()).toBeFocused();
  });
});
