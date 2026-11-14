import { expect, test, type Locator, type Page } from '@playwright/test';

import { chooseManually, overflow, ready, seriousViolations, settled, shotPath } from './helpers.ts';

// The way an engine is chosen by hand lists, after the pairs of that engine that fit this PC, the ones
// that fit nowhere: each with a compact warning and the figures (what it needs against what this PC has),
// never recommended and never greyed out without a word, and set up only after one confirmation. The PC
// is a colleague's RTX 4090 with 47.6 GiB of system memory (`?pairs=rtx4090`), Strata installed: Unsloth's
// UD-IQ4_XS needs 73 GB of system memory there. Screenshots: target/desktop-shots/own-model/too-big-<lang>.png.

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();
const heading = (page: Page): Locator => page.getByRole('heading', { level: 1 });

const WORDS = {
  en: {
    model: 'Choose a model',
    warning: 'Probably does not fit: needs 73 GB of system memory, this PC has 47 GB',
    ask: 'Qwen3.8 Flash Next UD-IQ4_XS (Unsloth) probably does not fit this PC. It may fail to load or be very slow. Set it up anyway?',
    setUp: 'Set up',
    anyway: 'Set up anyway',
    cancel: 'Cancel',
    footnote: 'Under “Choose manually” they are listed with their engine, with a warning.',
  },
  de: {
    model: 'Modell wählen',
    warning: 'Passt wahrscheinlich nicht: braucht 73 GB Arbeitsspeicher, dieser PC hat 47 GB',
    ask: 'Qwen3.8 Flash Next UD-IQ4_XS (Unsloth) passt wahrscheinlich nicht auf diesen PC. Es kann beim Laden scheitern oder sehr langsam sein. Trotzdem einrichten?',
    setUp: 'Einrichten',
    anyway: 'Trotzdem einrichten',
    cancel: 'Abbrechen',
    footnote: 'Unter „Selbst wählen“ stehen sie bei ihrer Engine, mit Warnung.',
  },
} as const;

/** The model step of the wizard with Strata installed, reached by "Choose manually". */
async function strataModelStep(page: Page, lang: 'en' | 'de'): Promise<void> {
  await page.goto(`/?scenario=empty&lang=${lang}&pairs=rtx4090#/models`);
  await ready(page);
  await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch(action: unknown): Promise<string> };
    await api.dispatch({
      action: 'adopt_runtime',
      registration: { id: 'strata-1', backend: 'strata', label: 'strata', version: '0.1.57', program: '/opt/strata/bin/python', runtime_dir: null, ownership: 'adopted', source: null, integrity: null, previous: [] },
    });
  });
  await page.evaluate(() => {
    window.location.hash = '#/wizard';
  });
  await expect(heading(page)).toBeVisible();
  // The recommendation names what was left out, and where those pairs are.
  await expect(page.getByText(WORDS[lang].footnote).first()).toBeVisible();
  await chooseManually(page);
  await expect(page.locator('[role="radio"][value="strata"]')).toBeChecked();
  await primary(page).click();
  await expect(heading(page)).toHaveText(WORDS[lang].model, { timeout: 15_000 });
}

for (const lang of ['en', 'de'] as const) {
  test(`the pairs that do not fit come after the ones that fit, with the figures, and need one confirmation (${lang})`, async ({ page }) => {
    const words = WORDS[lang];
    await strataModelStep(page, lang);
    const rows = page.locator('[data-pair]');
    // Strata's three fitting pairs first, then the one that fits nowhere.
    await expect(rows).toHaveCount(4);
    await expect(rows.last()).toHaveAttribute('data-pair', 'strata-unsloth-ud-iq4-xs');
    await expect(page.locator('[data-too-big]')).toHaveCount(1);
    const big = page.locator('[data-too-big]');
    await expect(big).toContainText(words.warning);
    for (const fitting of await rows.locator(':scope:not([data-too-big])').all()) await expect(fitting).not.toContainText(words.warning);
    // Never greyed out: the button is there and can be pressed; the press asks first.
    const setUp = big.getByRole('button', { name: words.setUp, exact: true });
    await expect(setUp).toBeEnabled();
    await setUp.click();
    await expect(big.getByRole('alert')).toContainText(words.ask);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('own-model', 'too-big', lang) });
    await big.getByRole('button', { name: words.cancel }).click();
    await expect(big.getByRole('alert')).toHaveCount(0);
    await big.getByRole('button', { name: words.setUp, exact: true }).click();
    await big.getByRole('button', { name: words.anyway }).click();
    // The setup runs, and the recommendation step shows its progress.
    await expect(page.locator('[data-part="model"]')).toBeVisible({ timeout: 15_000 });
  });
}
