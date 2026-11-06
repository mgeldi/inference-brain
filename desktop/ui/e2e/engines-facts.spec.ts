import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Engines screen over a product that has the facts but no source of newer versions (T-09J): the
// state of the real product today. The switch is held back with its reason, nothing is offered, and
// every other fact still draws. Screenshots go to target/desktop-shots/engines/engines-nofeed-<theme>-<lang>.png.

async function open(page: Page, query: string, theme: 'dark' | 'light' = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/engines`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('[data-row]').first()).toBeVisible();
}

const row = (page: Page, key: string): Locator => page.locator(`[data-row="${key}"]`);
const offers = (page: Page, lang: string): Locator =>
  lang === 'de' ? page.getByRole('switch', { name: 'Ungetestete Versionen anbieten' }) : page.getByRole('switch', { name: 'Offer untested versions' });

for (const theme of ['dark', 'light'] as const) {
  test(`with no source of newer versions the switch is held back with its reason (${theme})`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'scenario=ready&lang=en&facts=nofeed', theme);
    await expect(offers(page, 'en')).toBeDisabled();
    await expect(offers(page, 'en')).not.toBeChecked();
    await expect(page.getByText('That check is not part of this version.')).toBeVisible();
    // The other facts are still told: how far builds are tested, what needs repair, the pinned version.
    await expect(row(page, 'llama-cpp-b11960')).toContainText('Tested, pinned');
    await expect(row(page, 'llama-cpp-mtp-fix')).toContainText('Untested');
    await expect(row(page, 'ninfer-0.7.0-gsq')).toContainText('CUDA toolkit 13.0 is missing');
    await expect(page.getByText(/b\d+ newer, untested/)).toHaveCount(0);
    await expect(page.getByText(/update(s)? available/)).toHaveCount(0);
    expect(await calls(page)).not.toContain('engines.setOffers true');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('engines', 'engines', `nofeed-${theme}-en`) });
  });
}

test('the same state in German holds the switch back in the same way', async ({ page }) => {
  await open(page, 'scenario=ready&lang=de&facts=nofeed');
  await expect(offers(page, 'de')).toBeDisabled();
  await expect(page.getByText('Diese Prüfung gehört nicht zu dieser Version.')).toBeVisible();
  await settled(page);
  await page.screenshot({ path: shotPath('engines', 'engines', 'nofeed-dark-de') });
});
