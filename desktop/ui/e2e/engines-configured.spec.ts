import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// A PC whose catalog defines its engines itself (`facts=configured`): `[backends.*]` blocks, nothing
// installed or adopted through the product. The Engines screen lists them as the engines they are (never as
// "not installed"), with their own versions, says where a program is gone with its path, offers no repair,
// and shows the glyph as health, "in use" as a tag of its own. Removing one is `engines-remove-configured.spec.ts`.
// Screenshots go to target/desktop-shots/engines-configured/.

type Theme = (typeof THEMES)[number];

async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/engines`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('[data-row]').first()).toBeVisible();
}

const row = (page: Page, key: string): Locator => page.locator(`[data-row="${key}"]`);

test.describe('the_engines_of_the_configuration_are_installed_engines', () => {
  test('are listed with their versions, never as not installed, and the head counts them', async ({ page }) => {
    await open(page, 'scenario=ready&facts=configured&lang=en');
    await expect(page.getByText('No engine installed')).toHaveCount(0);
    // No row is **named** "Not installed". EN4 adds a row of its own beside such a family — the offer of
    // the tested version — and the state that word names belongs to that offer, never to the engine.
    await expect(page.getByRole('button', { name: 'Not installed', exact: true })).toHaveCount(0);
    await expect(page.getByText('8 builds ready')).toBeVisible();
    await expect(page.getByText('1 needs repair')).toBeVisible();
    await expect(row(page, 'llama-cpp')).toContainText('From your configuration');
    await expect(row(page, 'llama-cpp')).toContainText('Same version as the tested one');
    await expect(row(page, 'llama-cpp')).toContainText('b12977');
    await expect(row(page, 'strata')).toContainText('Inference Brain tested');
    await expect(row(page, 'ninfer-gsq')).toContainText('Version unknown');
    // The wording of the old status column is gone.
    await expect(page.getByText('Tested:')).toHaveCount(0);
  });

  test('says where a program is gone, with its path, and offers no repair', async ({ page }) => {
    await open(page, 'scenario=ready&facts=configured&lang=en');
    await expect(row(page, 'vllm')).toContainText('Program not found: /opt/engines/vllm-env/.venv/bin/vllm');
    await expect(row(page, 'vllm').getByRole('button', { name: 'Repair', exact: true })).toHaveCount(0);
    // The row opens its panel, which says why nothing is repaired from here.
    await row(page, 'vllm').getByRole('button').first().click();
    await expect(page.getByText('Put the program back where it is expected, point the configuration at it, or remove the engine', { exact: false })).toBeVisible();
  });

  test('keeps the glyph for health and shows "in use" as a tag of its own', async ({ page }) => {
    await open(page, 'scenario=ready&facts=configured&lang=en');
    await expect(row(page, 'ninfer').locator('[data-glyph]')).toHaveAttribute('data-glyph', 'ready');
    await expect(row(page, 'llama-cpp').locator('[data-glyph]')).toHaveAttribute('data-glyph', 'ready');
    await expect(row(page, 'vllm').locator('[data-glyph]')).toHaveAttribute('data-glyph', 'failed');
    await expect(row(page, 'strata').locator('[data-in-use]')).toHaveText('In use');
    // The model that runs, Swift, runs on Strata: llama.cpp is configured and healthy, and not in use.
    await expect(row(page, 'llama-cpp').locator('[data-in-use]')).toHaveCount(0);
    await expect(row(page, 'ninfer').locator('[data-in-use]')).toHaveCount(0);
  });

  test('offers the removal of a block of the configuration, enabled, in its own words (F13)', async ({ page }) => {
    await open(page, 'scenario=ready&facts=configured&lang=en');
    await row(page, 'ninfer').getByRole('button', { name: /More actions/ }).click();
    const remove = page.getByRole('menuitem', { name: /Remove from configuration/ });
    await expect(remove).toBeEnabled();
    await expect(remove).not.toHaveAttribute('data-disabled', '');
    // The old "Inference Brain does not remove it" reason is gone; the plain entry is not offered for it.
    await expect(remove).not.toContainText('does not remove');
    await expect(page.getByRole('menuitem', { name: /^Remove…$/ })).toHaveCount(0);
  });

  test('asks the product to read the files again when Check again is pressed', async ({ page }) => {
    await open(page, 'scenario=ready&facts=configured&lang=en');
    await row(page, 'vllm').getByRole('button').first().click();
    await page.getByRole('button', { name: 'Check again' }).click();
    await expect.poll(() => calls(page)).toContain('dispatch refresh');
  });

  test('says in plain words that the configuration could not be read in full, and still lists the engines', async ({ page }) => {
    await open(page, 'scenario=ready&facts=unreadable&lang=en');
    await expect(page.getByText('The configuration could not be read in full.')).toBeVisible();
    await expect(page.getByText('Details are in the logs.', { exact: false })).toBeVisible();
    await expect(row(page, 'llama-cpp')).toBeVisible();
    // What the loader said is for the log: none of it is in the window.
    await expect(page.getByText('the machine overlay has a key')).toHaveCount(0);
    await open(page, 'scenario=ready&facts=unreadable&lang=de');
    await expect(page.getByText('Die Konfiguration ließ sich nicht vollständig lesen.')).toBeVisible();
  });
});

test.describe('the_configured_screen_reads_in_both_languages_and_themes', () => {
  for (const theme of THEMES) {
    for (const lang of LANGS) {
      test(`has no overflow and no serious violation in ${theme} and ${lang}`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        for (const facts of ['configured', 'unreadable']) {
          await open(page, `scenario=ready&facts=${facts}&lang=${lang}`, theme);
          await settled(page);
          expect(await overflow(page), facts).toBeLessThanOrEqual(0);
          expect(await seriousViolations(page), facts).toEqual([]);
          await page.screenshot({ path: shotPath('engines-configured', `engines-${facts}`, `${theme}-${lang}`) });
        }
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }
});
