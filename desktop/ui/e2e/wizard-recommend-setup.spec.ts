import { expect, test, type Locator, type Page } from '@playwright/test';

import { THEMES } from '../src/api/fixtureOptions.ts';
import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The one-button setup, seen from the recommendation step. The fixture plays the chain of the shell
// on timers (`?pairsetup=`, `fixturePairSetup.ts`): the engine installs in 1.5 s, the model downloads in 4 s in
// eight steps, the start takes half a second. The step shows the driver job's progress, a failure with the way
// on, a cancel that asks first while the model comes down, and the end. Screenshots go to
// target/desktop-shots/z3c/setup-<name>.png:
//   setup-running-{en,de}, setup-running-en-800x520, setup-cancel-{en,de}, setup-failed-{en,de},
//   setup-another-model-{en,de}, setup-cancelled-en, setup-done-{en,de}, setup-cancel-verifying-{en,de},
//   setup-old-catalog-{en,de}

type Lang = 'en' | 'de' | 'xx';

const TOP = 'Swift 1.5 IQ3_S';

const footer = (page: Page): Locator => page.locator('footer');
const primary = (page: Page): Locator => footer(page).getByRole('button').last();
const heading = (page: Page): Locator => page.getByRole('heading', { level: 1 });
const row = (page: Page, part: 'engine' | 'model' | 'start'): Locator => page.locator(`[data-part="${part}"]`);

const WORDS = {
  en: { setUp: 'Set up and start', cancel: 'Cancel setup', tryAgain: 'Try again', manually: 'Choose manually', settingUp: 'Setting up', keep: 'Keep setting up' },
  de: { setUp: 'Einrichten und starten', cancel: 'Einrichtung abbrechen', tryAgain: 'Erneut versuchen', manually: 'Selbst wählen', settingUp: 'Wird eingerichtet', keep: 'Weiter einrichten' },
  xx: { setUp: '', cancel: '', tryAgain: '', manually: '', settingUp: '', keep: '' },
} as const;

function stepNumber(page: Page): Promise<number> {
  return page.evaluate(() => {
    const item = document.querySelector('[aria-current="step"]')?.closest('li');
    return item?.parentElement === null || item === null || item === undefined ? 0 : [...item.parentElement.children].indexOf(item) + 1;
  });
}

/** The recommendation step on an empty machine, the chain scripted by `pairsetup`. */
async function open(page: Page, pairsetup: string, lang: Lang = 'en', theme: (typeof THEMES)[number] = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?scenario=empty&lang=${lang}&theme=${theme}&pairsetup=${pairsetup}#/wizard`);
  await ready(page);
  await expect(heading(page)).toBeVisible();
  await expect.poll(() => stepNumber(page)).toBe(2);
}

/** Presses "Set up and start". */
async function press(page: Page): Promise<void> {
  await primary(page).click();
}

/** The model row has come to `percent` of the download, which the eight ticks of the fixture pass in turn. */
async function downloaded(page: Page, percent: RegExp): Promise<void> {
  await expect(row(page, 'model')).toContainText(percent);
}

async function calm(page: Page): Promise<void> {
  await page.evaluate(() => {
    for (const element of document.querySelectorAll('main *')) element.scrollTop = 0;
  });
  await settled(page);
}

async function shot(page: Page, name: string, size?: { width: number; height: number }): Promise<void> {
  const before = page.viewportSize();
  if (size !== undefined) await page.setViewportSize(size);
  await calm(page);
  await page.screenshot({ path: shotPath('z3c', 'setup', name) });
  if (before !== null && size !== undefined) await page.setViewportSize(before);
}

test.describe('the chain runs to its end', () => {
  test('press, the progress, the loading step with the model, and the done step', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'ok');
    await press(page);

    // The step becomes the progress: the head, the lead, three parts, and the footer is busy.
    await expect(heading(page)).toHaveText(`Setting up ${TOP}`);
    await expect(page.getByText('The engine, then the model, then the start. Closing the window does not stop it.')).toBeVisible();
    await expect(page.locator('[data-part]')).toHaveCount(3);
    await expect(row(page, 'engine')).toContainText('Engine');
    await expect(row(page, 'start')).toContainText('Waits for the model');
    await expect(footer(page).getByRole('button', { name: 'Setting up' })).toHaveAttribute('aria-busy', 'true');
    await expect(footer(page).getByRole('button', { name: 'Back' })).toBeDisabled();
    await expect(footer(page).getByRole('button', { name: 'Cancel setup' })).toBeEnabled();
    // The engine installs first; the model waits for it.
    await expect(row(page, 'engine')).toHaveAttribute('data-state', 'running');
    await expect(row(page, 'model')).toContainText('Waits for the engine');
    await expect(row(page, 'engine')).toContainText('Strata 0.9.2 · installed');
    // The model downloads with its bytes and its percent, and a bar; the note says what a cancel does.
    // The words and the bar are read in one look: the fixture's next tick comes half a second later.
    const progress = (): Promise<{ words: string; bar: string | null }> =>
      row(page, 'model').evaluate((part) => ({
        words: part.textContent,
        bar: part.querySelector('[role="progressbar"]')?.getAttribute('aria-valuenow') ?? null,
      }));
    await expect.poll(progress, { intervals: [50] }).toEqual({
      words: expect.stringMatching(/Downloading · \d+(\.\d)? of 78.0\u00a0GB · 38%/),
      bar: '38',
    });
    await expect(page.getByText('Cancelling deletes only what was newly downloaded; files that were already on this PC stay.')).toBeVisible();
    await expect(row(page, 'start')).toContainText('Waits for the model');
    await shot(page, 'running-en');
    await shot(page, 'running-en-800x520', { width: 800, height: 520 });

    // The chain ended well and started the model: the loading step, with the model it set up.
    // The running chain is on that step too: its end is the heading without the model's name.
    await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(6);
    await expect(heading(page)).toHaveText('Setting up', { timeout: 15_000 });
    // The dashboard goes loading and then ready (the fixture's switch): the step offers to go on.
    await expect(primary(page)).toHaveText('Continue', { timeout: 15_000 });
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(7);
    await shot(page, 'done-en');
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('the same in German', async ({ page }) => {
    await open(page, 'ok', 'de');
    await press(page);
    await expect(heading(page)).toHaveText(`${TOP} wird eingerichtet`);
    await expect(page.getByText('Erst die Engine, dann das Modell, dann der Start. Das Fenster zu schließen hält nichts an.')).toBeVisible();
    await expect(row(page, 'engine')).toContainText('Strata 0.9.2 · installiert');
    await downloaded(page, /Wird heruntergeladen · \d+(,\d)? von 78,0\u00a0GB · 38\u00a0%/);
    await expect(page.getByText('Abbrechen löscht nur, was neu heruntergeladen wurde; Dateien, die schon auf diesem PC lagen, bleiben.')).toBeVisible();
    await expect(row(page, 'start')).toContainText('Wartet auf das Modell');
    await shot(page, 'running-de');
    await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(6);
    await expect(primary(page)).toHaveText('Weiter', { timeout: 15_000 });
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(7);
    await shot(page, 'done-de');
  });

  test('an engine that is already installed is skipped, and says so', async ({ page }) => {
    await open(page, 'installed');
    await press(page);
    await expect(row(page, 'engine')).toContainText('Strata 0.9.2 · already installed');
    await expect(row(page, 'engine')).toHaveAttribute('data-state', 'skipped');
    await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(6);
  });
});

test.describe('a part fails', () => {
  test('the download: what is done stays done, the job words are kept, and Try again goes on and succeeds', async ({ page }) => {
    await open(page, 'fail-download');
    await press(page);

    await expect(heading(page)).toHaveText(`${TOP} is not set up yet`, { timeout: 15_000 });
    await expect(page.getByText('What is done stays done. Try again continues where it stopped.')).toBeVisible();
    await expect(row(page, 'engine')).toContainText('Strata 0.9.2 · installed');
    await expect(row(page, 'model')).toContainText('The model could not be downloaded. Details are in the logs.');
    await expect(row(page, 'model')).toContainText('huggingface.co answered 503 (Service Unavailable)');
    await expect(row(page, 'start')).toContainText('Not started');
    await expect(footer(page).getByRole('button')).toHaveCount(3);
    await expect(footer(page).getByRole('button', { name: 'Choose manually' })).toBeEnabled();
    await expect(primary(page)).toHaveText('Try again');
    await shot(page, 'failed-en');

    await primary(page).click();
    // The second press succeeds: the progress again, then the loading step.
    await expect(heading(page)).toHaveText(`Setting up ${TOP}`);
    await expect.poll(() => stepNumber(page), { timeout: 20_000 }).toBe(6);
  });

  test('the same in German, and Choose manually leaves to the engine step; Back returns to the choice', async ({ page }) => {
    await open(page, 'fail-download', 'de');
    await press(page);
    await expect(heading(page)).toHaveText(`${TOP} ist noch nicht eingerichtet`, { timeout: 15_000 });
    await expect(row(page, 'model')).toContainText('Das Modell ließ sich nicht herunterladen. Details stehen in den Logs.');
    // The spoken summary joins the parts with ". ": a part that ends a sentence got a second period.
    await expect(page.getByRole('status').filter({ hasText: 'Modell:' })).toContainText('in den Logs. Start:');
    await expect(primary(page)).toHaveText('Erneut versuchen');
    await shot(page, 'failed-de');
    await footer(page).getByRole('button', { name: 'Selbst wählen' }).click();
    await expect.poll(() => stepNumber(page)).toBe(3);
    await footer(page).getByRole('button').first().click();
    await expect.poll(() => stepNumber(page)).toBe(2);
    // The person moved on from the failure: the recommendation is the choice again.
    await expect(page.getByRole('radiogroup', { name: 'Empfohlene Modelle' })).toBeVisible();
    await expect(primary(page)).toHaveText(WORDS.de.setUp);
  });

  test('the memory check stops the start: "Lower the memory" leads to the memory step with the model', async ({ page }) => {
    await open(page, 'fail-start-memory');
    await press(page);
    await expect(heading(page)).toHaveText(`${TOP} is not set up yet`, { timeout: 15_000 });
    await expect(row(page, 'engine')).toHaveAttribute('data-state', 'done');
    await expect(row(page, 'model')).toContainText('Downloaded and added');
    await expect(row(page, 'start')).toContainText('The memory check stopped the start. A smaller memory (context) helps.');
    await expect(primary(page)).toHaveText('Lower the memory');
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(5);
    await expect(heading(page)).toHaveText('Memory and speed');
    await expect(page.getByText(TOP).first()).toBeVisible();
  });
});

test.describe('a cancel', () => {
  test('asks first while the model comes down; Keep setting up goes on, Cancel setup ends the chain cancelled', async ({ page }) => {
    await open(page, 'ok');
    await press(page);
    await downloaded(page, /Downloading · /);
    await footer(page).getByRole('button', { name: 'Cancel setup' }).click();

    const dialog = page.getByRole('dialog', { name: 'Cancel the setup?' });
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText('What was newly downloaded (up to ');
    await expect(dialog).toContainText('is deleted. Files that were already on this PC and the engine stay.');
    await shot(page, 'cancel-en');
    await dialog.getByRole('button', { name: 'Keep setting up' }).click();
    await expect(dialog).toBeHidden();
    // It goes on.
    await expect(heading(page)).toHaveText(`Setting up ${TOP}`);
    await footer(page).getByRole('button', { name: 'Cancel setup' }).click();
    await dialog.getByRole('button', { name: 'Cancel setup' }).click();

    await expect(heading(page)).toHaveText('Setup cancelled');
    // The cancel deleted what it was downloading: the page promises no continuation of it.
    await expect(page.getByRole('main')).toContainText('Try again downloads it from the start.');
    await expect(page.getByRole('main')).not.toContainText('continues where it stopped');
    await expect(row(page, 'engine')).toHaveAttribute('data-state', 'done');
    await expect(row(page, 'model')).toContainText('Cancelled');
    await expect(row(page, 'start')).toContainText('Not started');
    await expect(primary(page)).toHaveText('Try again');
    await shot(page, 'cancelled-en');
    // The chain stopped: nothing moves on to the loading step.
    await page.waitForTimeout(1500);
    expect(await stepNumber(page)).toBe(2);
  });

  test('asks while the file is checked and claims no size: what lay here stays; Keep setting up goes on checking', async ({ page }) => {
    await open(page, 'ok');
    await press(page);
    await expect(row(page, 'model')).toContainText('Checking the files', { timeout: 15_000 });
    await footer(page).getByRole('button', { name: 'Cancel setup' }).click();

    const dialog = page.getByRole('dialog', { name: 'Cancel the setup?' });
    await expect(dialog).toBeVisible();
    // The dialog said 33.9 GB would be deleted while adopted files were checked, and all stayed.
    await expect(dialog).toContainText('Files that were already on this PC stay');
    await expect(dialog).not.toContainText('GB');
    await shot(page, 'cancel-verifying-en');
    await dialog.getByRole('button', { name: 'Keep setting up' }).click();
    await expect(dialog).toBeHidden();
    // the check goes on, and the chain ends well: the loading step
    await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(6);
  });

  test('confirming while the file is checked ends the chain cancelled, with nothing done after it', async ({ page }) => {
    await open(page, 'ok');
    await press(page);
    await expect(row(page, 'model')).toContainText('Checking the files', { timeout: 15_000 });
    await footer(page).getByRole('button', { name: 'Cancel setup' }).click();
    await page.getByRole('dialog', { name: 'Cancel the setup?' }).getByRole('button', { name: 'Cancel setup' }).click();
    await expect(heading(page)).toHaveText('Setup cancelled');
    await expect(row(page, 'model')).toContainText('Cancelled');
    await expect(row(page, 'start')).toContainText('Not started');
  });

  test('in German', async ({ page }) => {
    await open(page, 'ok', 'de');
    await press(page);
    await downloaded(page, /Wird heruntergeladen · /);
    await footer(page).getByRole('button', { name: 'Einrichtung abbrechen' }).click();
    const dialog = page.getByRole('dialog', { name: 'Einrichtung abbrechen?' });
    await expect(dialog).toContainText('Was neu heruntergeladen wurde (bis zu ');
    await expect(dialog.getByRole('button', { name: 'Weiter einrichten' })).toBeVisible();
    await shot(page, 'cancel-de');
    await dialog.getByRole('button', { name: 'Einrichtung abbrechen' }).click();
    await expect(heading(page)).toHaveText('Einrichtung abgebrochen');
  });

  test('while the engine installs, it needs no question', async ({ page }) => {
    await open(page, 'ok');
    await press(page);
    await expect(row(page, 'engine')).toHaveAttribute('data-state', 'running');
    await footer(page).getByRole('button', { name: 'Cancel setup' }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(heading(page)).toHaveText('Setup cancelled');
    await expect(row(page, 'engine')).toContainText('Cancelled');
    await expect(row(page, 'model')).toContainText('Not started');
  });
});

test.describe('the window closed and opened again', () => {
  test('shows the chain that goes on in the shell from where it is, and follows it to the loading step', async ({ page }) => {
    await open(page, 'ok');
    await press(page);
    await downloaded(page, /Downloading · /);
    // "Set up later" leaves the wizard; the chain goes on in the shell.
    await page.evaluate(() => {
      window.location.hash = '#/models';
    });
    await expect(heading(page).first()).toBeVisible();
    await page.evaluate(() => {
      window.location.hash = '#/wizard';
    });
    // The running chain is the download and the start: the list marks "Load".
    await expect.poll(() => stepNumber(page)).toBe(6);
    await expect(heading(page)).toHaveText(`Setting up ${TOP}`);
    await expect(row(page, 'engine')).toContainText('Strata 0.9.2 · installed');
    await expect(row(page, 'model')).toContainText(/Downloading · |Downloaded and added/);
    await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(6);
  });

  test('outside the wizard the setup is seen on Home and Models, with its progress, the way back and a cancel that asks (WIN-166)', async ({ page }) => {
    await open(page, 'ok');
    await press(page);
    await downloaded(page, /Downloading · /);
    await page.evaluate(() => {
      window.location.hash = '#/';
    });
    const home = page.getByRole('region', { name: 'A setup is running' });
    await expect(home).toBeVisible();
    await expect(home).toContainText(`Setting up ${TOP}`);
    await expect(page.getByRole('main')).not.toContainText('Set up your first model');

    await page.evaluate(() => {
      window.location.hash = '#/models';
    });
    const strip = page.getByRole('region', { name: 'Downloads in progress' });
    await expect(strip).toContainText(`Setting up ${TOP}`);
    await expect(strip.getByRole('progressbar')).toBeVisible();
    // The cancel of a setup is said in words, as the wizard says it.
    await strip.getByRole('button', { name: `Cancel setup: ${TOP}` }).click();
    const dialog = page.getByRole('dialog', { name: 'Cancel the setup?' });
    await expect(dialog).toBeVisible();
    await dialog.getByRole('button', { name: 'Keep setting up' }).click();
    await expect(dialog).toBeHidden();

    // The way back lands on the running chain's progress, the "Load" step.
    await strip.getByRole('button', { name: `Show the setup of ${TOP}` }).click();
    await expect.poll(() => stepNumber(page)).toBe(6);
    await expect(heading(page)).toHaveText(`Setting up ${TOP}`);
  });

  test('Home shows a setup that runs beside a model that is already set up, with its cancel (WIN-166)', async ({ page }) => {
    // The tester's way: a model runs, and Models opens the recommendation for this PC.
    await page.goto(`/?scenario=ready&lang=de&theme=dark&pairsetup=ok#/models`);
    await ready(page);
    await page.locator('[data-slot="open-recommendation"]').first().click();
    await expect.poll(() => stepNumber(page)).toBe(2);
    await press(page);
    await downloaded(page, /Wird heruntergeladen · /);
    await page.evaluate(() => {
      window.location.hash = '#/';
    });
    const card = page.getByRole('region', { name: 'Eine Einrichtung läuft' });
    await expect(card).toBeVisible();
    await expect(card).toContainText(`${TOP} wird eingerichtet`);
    await expect(card.getByRole('button', { name: `Einrichtung abbrechen: ${TOP}` })).toBeVisible();
  });
});

test.describe('a catalog of the older format', () => {
  test('stops the model part before anything is downloaded, and says what to do', async ({ page }) => {
    await open(page, 'old-catalog');
    await press(page);
    await expect(heading(page)).toHaveText(`${TOP} is not set up yet`, { timeout: 15_000 });
    await expect(row(page, 'model')).toContainText('The catalog is in an older format, which cannot say where this model runs. Nothing was downloaded.');
    await expect(row(page, 'model')).toContainText('“ib migrate”');
    await expect(row(page, 'model')).not.toContainText('was downloaded but');
    await expect(row(page, 'start')).toContainText('Not started');
    await shot(page, 'old-catalog-en');
  });

  test('in German', async ({ page }) => {
    await open(page, 'old-catalog', 'de');
    await press(page);
    await expect(row(page, 'model')).toContainText('Es wurde nichts heruntergeladen. „ib migrate“ aktualisiert den Katalog', { timeout: 15_000 });
    await shot(page, 'old-catalog-de');
  });
});

test.describe('the progress is told to a screen reader once per part, not once per byte count', () => {
  test('the list is no live region, and one status line names the parts and their states', async ({ page }) => {
    await open(page, 'ok');
    await press(page);
    const status = page.getByLabel('Progress of the setup').locator('[role="status"]');
    await expect(status).toContainText('Engine: Strata 0.9.2 · installed. Model: Working. Start: Waits for the model');
    await expect(page.locator('[data-part]').first().locator('xpath=ancestor::ul')).not.toHaveAttribute('aria-live', /./);
    const before = await status.textContent();
    await downloaded(page, /Downloading · /);
    await expect.poll(() => status.textContent()).toBe(before);
  });
});

test.describe('another model runs', () => {
  for (const lang of ['en', 'de'] as const) {
    test(`the model is set up and not started, and Continue leads to the last step (${lang})`, async ({ page }) => {
      await open(page, 'another-model', lang);
      await press(page);
      const words = lang === 'en' ? { title: `${TOP} is set up`, body: 'Another model is running, so it was not started. Models starts it.', next: 'Continue' } : { title: `${TOP} ist eingerichtet`, body: 'Ein anderes Modell läuft, daher wurde es nicht gestartet. „Modelle“ startet es.', next: 'Weiter' };
      await expect(page.getByText(words.title)).toBeVisible({ timeout: 15_000 });
      await expect(page.getByText(words.body)).toBeVisible();
      // like every view of the step, this one takes the focus to its heading
      await expect(heading(page)).toBeFocused();
      await expect(heading(page)).toHaveText(words.title);
      await expect(primary(page)).toHaveText(words.next);
      expect(await stepNumber(page)).toBe(2);
      await shot(page, `another-model-${lang}`);
      await primary(page).click();
      await expect.poll(() => stepNumber(page)).toBe(7);
    });
  }
});

test.describe('a build with no one-button setup', () => {
  test('keeps the button off, with its reason, and the manual way open', async ({ page }) => {
    await open(page, 'off');
    await expect(primary(page)).toBeDisabled();
    await expect(page.locator('#wizard-reason')).toHaveText('Setting up by itself is not available in this build yet.');
    await footer(page).getByRole('button', { name: 'Choose manually' }).click();
    await expect.poll(() => stepNumber(page)).toBe(3);
  });
});

test.describe('the running state fits the window and is clean', () => {
  for (const lang of ['en', 'de', 'xx'] as const) {
    for (const theme of THEMES) {
      test(`${theme} ${lang}, at 1440 x 900 and 800 x 520`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await open(page, 'ok', lang, theme);
        await press(page);
        await expect(row(page, 'model')).toHaveAttribute('data-state', 'running');
        expect(await overflow(page), 'at 1440 x 900').toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        await page.setViewportSize({ width: 800, height: 520 });
        await settled(page);
        expect(await overflow(page), 'at 800 x 520').toBeLessThanOrEqual(0);
        expect(await seriousViolations(page), 'small').toEqual([]);
        if (lang === 'xx' && theme === 'dark') await shot(page, 'running-xx-800x520');
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }

  test('a failed state fits the window in the pseudo-locale', async ({ page }) => {
    await open(page, 'fail-download', 'xx');
    await press(page);
    await expect(page.locator('[data-part="model"][data-state="failed"]')).toBeVisible({ timeout: 15_000 });
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
  });
});
