import { expect, test, type Locator, type Page } from '@playwright/test';

import { THEMES } from '../src/api/fixtureOptions.ts';
import { calls, chooseManually, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Z1-6: Strata installs from the window like llama.cpp does. The plan shows what both archives weigh,
// the time at the line rate the window uses for models, where they come from, and that a cancelled
// download starts over (the downloader keeps nothing between two installs); a PC the recipe refuses
// says why in words, naming the driver; the progress is one bar over both archives, and a cancel at about
// half leaves nothing registered. The fixture's Strata is two archives of 95.3 MB and 687.1 MB, 782.4 MB
// together (`?strata=cuda12`: an engine of 902.5 MB, 997.8 MB together; `driver_old`, `card_old`, `no_card`
// and `unknown` are the PCs the recipe refuses).
//   <screen>-<theme>-<lang>.png in target/desktop-shots/z16/: the states a person meets.

type Lang = 'en' | 'de';
type Theme = (typeof THEMES)[number];

const WORDS = {
  en: {
    install: 'Install',
    cancel: 'Cancel',
    title: 'Install Strata 0.9.2',
    noPlan: 'No automatic install',
    adopt: 'Adopt existing…',
    startsOver: 'what was downloaded is kept: a new try continues where it stopped',
    cancelled: 'Install of Strata cancelled',
    cancelledBody: 'What was downloaded is kept. A new try continues where it stopped.',
    installed: 'Strata 0.9.2 is installed',
    driver: 'The NVIDIA driver 570.86 is too old for Strata. It needs 575.51 or newer. Update the driver and try again.',
    card: 'its compute capability is 5.2, and the engines need 6.0 or newer',
    noCard: 'No NVIDIA graphics card was found on this PC.',
    unknown: 'The NVIDIA driver did not say which card this PC has',
  },
  de: {
    install: 'Installieren',
    cancel: 'Abbrechen',
    title: 'Strata 0.9.2 installieren',
    noPlan: 'Keine automatische Installation',
    adopt: 'Vorhandene übernehmen …',
    startsOver: 'bleibt das Heruntergeladene erhalten: Ein neuer Versuch setzt dort fort, wo er aufgehört hat',
    cancelled: 'Installation von Strata abgebrochen',
    cancelledBody: 'Das Heruntergeladene bleibt erhalten. Ein neuer Versuch setzt dort fort, wo er aufgehört hat.',
    installed: 'Strata 0.9.2 ist installiert',
    driver: 'Der NVIDIA-Treiber 570.86 ist zu alt für Strata; nötig ist 575.51 oder neuer. Den Treiber aktualisieren und es erneut versuchen.',
    card: 'Die Compute Capability der Karte ist 5.2, die Engines brauchen 6.0 oder neuer',
    noCard: 'Auf diesem PC wurde keine NVIDIA-Grafikkarte gefunden.',
    unknown: 'Der NVIDIA-Treiber hat nicht gemeldet, welche Karte dieser PC hat',
  },
} as const;

const row = (page: Page): Locator => page.locator('[data-row="missing:strata"]');
const dialog = (page: Page): Locator => page.getByRole('dialog');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
const bar = (page: Page): Locator => row(page).getByRole('progressbar');

/** The text of an element with the no-break spaces of the number formats written as plain ones. */
async function plainText(locator: Locator): Promise<string> {
  return (await locator.innerText()).replaceAll(' ', ' ');
}

async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/engines`);
  await ready(page);
  await expect(row(page)).toBeVisible();
}

async function openPlan(page: Page, lang: Lang): Promise<void> {
  await row(page).getByRole('button', { name: WORDS[lang].install, exact: true }).click();
  await expect(dialog(page)).toBeVisible();
}

/** The value of the progress bar of the Strata row, in percent. */
async function percent(page: Page): Promise<number> {
  return Number(await bar(page).getAttribute('aria-valuenow'));
}

/** One step of the fixture's install: the pace of the job's timers. */
const STEP_MS = 450;

for (const lang of ['en', 'de'] as const) {
  test.describe(`the plan of Strata in ${lang}`, () => {
    test('shows what both archives weigh, how long that takes, where from, and that a cancel starts over', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=empty&lang=${lang}`);
      await openPlan(page, lang);
      await expect(dialog(page)).toContainText(WORDS[lang].title);
      // 94.9 MB and 617.2 MB: the sum, and a minute at 100 Mbit/s.
      const words = await plainText(dialog(page));
      expect(words).toMatch(lang === 'en' ? /782\.4 MB · about 2 min at 100 Mbit\/s/ : /782,4 MB · etwa 2 Min\. bei 100 Mbit\/s/);
      expect(words).toContain('github.com');
      expect(words).toContain(lang === 'en' ? 'Contacts github.com' : 'Verbindet sich mit github.com');
      expect(words).toContain(WORDS[lang].startsOver);
      expect(words).not.toMatch(/Size is known|Die Größe steht fest/);
      await expect(dialog(page).getByRole('button', { name: WORDS[lang].install, exact: true })).toBeEnabled();
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('names the larger engine, and its size and time, for a card that needs it', async ({ page }) => {
      await open(page, `scenario=empty&lang=${lang}&strata=cuda12`);
      await openPlan(page, lang);
      const words = await plainText(dialog(page));
      expect(words).toMatch(lang === 'en' ? /997\.8 MB · about 2 min at 100 Mbit\/s/ : /997,8 MB · etwa 2 Min\. bei 100 Mbit\/s/);
      expect(words).toContain('575.51');
    });
  });
}

for (const lang of ['en', 'de'] as const) {
  test.describe(`a PC the recipe refuses, in ${lang}`, () => {
    const cases = [
      { pc: 'driver_old', says: WORDS[lang].driver },
      { pc: 'card_old', says: WORDS[lang].card },
      { pc: 'no_card', says: WORDS[lang].noCard },
      { pc: 'unknown', says: WORDS[lang].unknown },
    ] as const;
    for (const { pc, says } of cases) {
      test(`says why in words for ${pc}, offers adoption, and never the daemon's English`, async ({ page }) => {
        await open(page, `scenario=empty&lang=${lang}&strata=${pc}`);
        await openPlan(page, lang);
        await expect(dialog(page)).toContainText(WORDS[lang].noPlan);
        await expect(dialog(page)).toContainText(says);
        await expect(dialog(page).getByRole('button', { name: WORDS[lang].adopt })).toBeVisible();
        await expect(dialog(page).getByRole('button', { name: WORDS[lang].install, exact: true })).toHaveCount(0);
        expect(await dialog(page).innerText()).not.toMatch(/oldest driver|existing installations can still be adopted|error_code/);
        // Nothing was sent to install.
        expect(await calls(page)).not.toContain('dispatch install_runtime');
      });
    }
  });
}

for (const lang of ['en', 'de'] as const) {
  test.describe(`an install of two archives, in ${lang}`, () => {
    test('is one bar over both, a cancel at about half registers nothing, and the next try starts from the first byte', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await page.clock.install();
      await open(page, `scenario=empty&lang=${lang}`);
      await page.clock.pauseAt(new Date(Date.now() + 2_000));
      await openPlan(page, lang);
      await dialog(page).getByRole('button', { name: WORDS[lang].install, exact: true }).click();
      await expect(dialog(page)).toHaveCount(0);
      await expect(bar(page)).toBeVisible();

      // Nine steps: the first archive whole (94.9 MB, 13 %) and three sevenths of the second.
      await page.clock.runFor(9 * STEP_MS + 50);
      await expect.poll(() => percent(page)).toBeGreaterThanOrEqual(45);
      expect(await percent(page)).toBeLessThanOrEqual(56);
      expect(await calls(page)).toContain('dispatch install_runtime');
      await row(page).getByRole('button', { name: WORDS[lang].cancel }).click();

      await expect(toasts(page)).toContainText(WORDS[lang].cancelled);
      await expect(toasts(page)).toContainText(WORDS[lang].cancelledBody);
      await expect(bar(page)).toHaveCount(0);
      expect(await calls(page)).toContain('cancelJob');
      // Nothing is registered: the row is still the one of an engine that is not installed.
      await expect(row(page).getByRole('button', { name: WORDS[lang].install, exact: true })).toBeVisible();

      // Again: the bar starts at the beginning, not where the cancelled one stopped.
      await openPlan(page, lang);
      await dialog(page).getByRole('button', { name: WORDS[lang].install, exact: true }).click();
      await expect(bar(page)).toBeVisible();
      await page.clock.runFor(3 * STEP_MS + 50);
      await expect.poll(() => percent(page)).toBeLessThanOrEqual(14);
      // The rest of the job: the toast of its end lives on the page's clock too, so no more time than that is run.
      await page.clock.runFor(15 * STEP_MS);
      await expect(toasts(page)).toContainText(WORDS[lang].installed);
      await expect(page.locator('[data-row="missing:strata"]')).toHaveCount(0);
      // The installed build is registered under the plan's label, "Strata 0.9.2 (cuda13)": the row and the
      // panel name the engine once — "Strata (cuda13)", never "(cuda13)" nor "Strata Strata" (owner, rc16).
      const installed = page.locator('[data-row="strata-0.9.2"]');
      await expect(installed).toContainText('Strata (cuda13)');
      await installed.getByRole('button', { name: /^Strata \(cuda13\)/ }).click();
      await expect(page.locator('#engine-card-title')).toHaveText('Strata (cuda13)');
      expect(seen.problems).toEqual([]);
    });
  });
}

test.describe('the wizard installs Strata the same way', () => {
  const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();
  const strata = (page: Page): Locator => page.locator('[role="radio"][value="strata"]');

  async function engineStep(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
    await page.emulateMedia({ colorScheme: theme });
    await page.goto(`/?${query}&theme=${theme}#/wizard`);
    await ready(page);
    await primary(page).click();
    await chooseManually(page);
    await expect(strata(page)).toBeVisible();
  }

  for (const lang of ['en', 'de'] as const) {
    test(`the card says the size and the time, in ${lang}`, async ({ page }) => {
      await engineStep(page, `scenario=empty&lang=${lang}`);
      // Choosing by hand starts on the engine of the recommended pair (llama.cpp), so Strata is chosen on purpose.
      await strata(page).click();
      await expect(strata(page)).toBeChecked();
      const words = (await strata(page).innerText()).replaceAll(' ', ' ');
      expect(words).toMatch(lang === 'en' ? /782\.4 MB · about 2 min at 100 Mbit\/s/ : /782,4 MB · etwa 2 Min\. bei 100 Mbit\/s/);
    });

    test(`a PC that is refused says why in words, in ${lang}, and the step does not offer the install`, async ({ page }) => {
      await engineStep(page, `scenario=empty&lang=${lang}&strata=driver_old`);
      // On the card itself, where the person is looking, and not as a note below the whole list.
      await expect(strata(page).locator('[data-refused="strata"]')).toContainText(WORDS[lang].driver);
      await expect(strata(page).getByText(lang === 'en' ? 'Installs automatically' : 'Wird automatisch installiert')).toHaveCount(0);
      // The card can be chosen (the step starts on llama.cpp), and then the primary button is off.
      await strata(page).click();
      await expect(strata(page)).toBeChecked();
      await expect(primary(page)).toBeDisabled();
      expect(await page.locator('main').innerText()).not.toMatch(/The installation could not start|Die Installation konnte nicht gestartet werden/);
    });
  }

  test('a cancel at about half stops the install and keeps the step where it is', async ({ page }) => {
    await page.clock.install();
    await engineStep(page, 'scenario=empty&lang=en');
    await strata(page).click();
    await page.clock.pauseAt(new Date(Date.now() + 2_000));
    await primary(page).click();
    const bar = page.getByRole('progressbar');
    await expect(bar).toBeVisible();
    await page.clock.runFor(9 * STEP_MS + 50);
    await expect.poll(async () => Number(await bar.getAttribute('aria-valuenow'))).toBeGreaterThanOrEqual(45);
    await page.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(toasts(page)).toContainText('Install of Strata cancelled');
    await expect(toasts(page)).toContainText('What was downloaded is kept.');
    await expect(bar).toHaveCount(0);
    await expect(primary(page)).toHaveText('Install and continue');
    await expect(primary(page)).toBeEnabled();
  });
});

for (const theme of THEMES) {
  for (const lang of ['en', 'de'] as const) {
    test(`the states are clean and fit a 1280 x 860 window: ${theme}, ${lang}`, async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 860 });
      await page.clock.install();
      await open(page, `scenario=empty&lang=${lang}`, theme);
      await settled(page);
      await page.screenshot({ path: shotPath('z16', 'row', `${theme}-${lang}`) });
      expect(await overflow(page)).toBeLessThanOrEqual(0);

      await openPlan(page, lang);
      await settled(page);
      await page.screenshot({ path: shotPath('z16', 'plan', `${theme}-${lang}`) });
      expect(await seriousViolations(page)).toEqual([]);
      expect(await overflow(page)).toBeLessThanOrEqual(0);

      // The job runs on the page's clock: stopped here, it is moved step by step to about half.
      await page.clock.pauseAt(new Date(Date.now() + 2_000));
      await dialog(page).getByRole('button', { name: WORDS[lang].install, exact: true }).click();
      await page.clock.runFor(9 * STEP_MS + 50);
      await expect.poll(() => percent(page)).toBeGreaterThanOrEqual(45);
      await settled(page);
      await page.screenshot({ path: shotPath('z16', 'progress', `${theme}-${lang}`) });
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await row(page).getByRole('button', { name: WORDS[lang].cancel }).click();
      await expect(toasts(page)).toContainText(WORDS[lang].cancelled);
      await settled(page);
      await page.screenshot({ path: shotPath('z16', 'cancelled', `${theme}-${lang}`) });
      // Nothing runs any more, so the page's own timers can: the accessibility check needs them.
      await page.clock.resume();
      expect(await seriousViolations(page)).toEqual([]);
    });

    test(`the refusal is clean and fits: ${theme}, ${lang}`, async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 860 });
      await open(page, `scenario=empty&lang=${lang}&strata=driver_old`, theme);
      await openPlan(page, lang);
      await expect(dialog(page)).toContainText(WORDS[lang].driver);
      await settled(page);
      await page.screenshot({ path: shotPath('z16', 'refusal', `${theme}-${lang}`) });
      expect(await seriousViolations(page)).toEqual([]);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
    });
  }
}
