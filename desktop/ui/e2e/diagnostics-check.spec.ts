import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Settings → Diagnostics → Check configuration: nothing runs until a button is pressed; the report is the
// doctor's own lines with a status word each (the fixture's has two that are fine and one that needs a fix);
// the time of the last check is shown; a refused call is said, not shown as a report. Fixture mode only;
// screenshots go to target/desktop-shots/diagnostics-check/.

/** Opens Settings in the fixture: `query` is the fixture's options. */
async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/settings`);
  await ready(page);
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();
  await row(page).scrollIntoViewIfNeeded();
}

const row = (page: Page): Locator => page.locator('[data-setting="diagnostics-check"]');

const WORDS = {
  en: { title: 'Check configuration', run: 'Check', strict: 'Check every model strictly', ok: 'OK', fix: 'Needs a fix', last: /^Last check: \d{1,2}:\d{2}/ },
  de: { title: 'Konfiguration prüfen', run: 'Prüfen', strict: 'Alle Modelle streng prüfen', ok: 'OK', fix: 'Muss behoben werden', last: /^Letzte Prüfung: \d{1,2}:\d{2}/ },
} as const;

/** The result list of the row: one `li` per line the doctor reported. */
const lines = (page: Page): Locator => row(page).getByRole('list').getByRole('listitem');

test('nothing runs and nothing is shown until a button is pressed', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');

  await expect(row(page)).toContainText(WORDS.en.title);
  await expect(row(page).getByRole('button', { name: WORDS.en.run, exact: true })).toBeEnabled();
  await expect(row(page).getByRole('button', { name: WORDS.en.strict, exact: true })).toBeEnabled();
  await expect(lines(page)).toHaveCount(0);
  await expect(row(page)).not.toContainText('Last check');
  expect(await calls(page)).not.toContain('dispatch preflight');
});

for (const lang of ['en', 'de'] as const) {
  test(`Check shows the report as rows with a status word each, and the time of the check (${lang})`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`);
    await expect(row(page)).toContainText(words.title);

    await row(page).getByRole('button', { name: words.run, exact: true }).click();

    await expect(lines(page)).toHaveCount(3);
    await expect(lines(page).nth(0)).toContainText(words.ok);
    await expect(lines(page).nth(0)).toContainText('catalog');
    await expect(lines(page).nth(0)).toContainText('catalog loaded, 9 models');
    await expect(lines(page).nth(1)).toContainText(words.ok);
    await expect(lines(page).nth(2)).toContainText(words.fix);
    await expect(lines(page).nth(2)).toContainText('model fjord-120b');
    await expect(lines(page).nth(2)).toContainText('backend runtime `vllm` is not installed');
    expect(await lines(page).evaluateAll((items) => items.map((item) => item.getAttribute('data-status')))).toEqual(['pass', 'pass', 'fix']);
    await expect(row(page).getByRole('status')).toContainText(words.last);
    expect(await calls(page)).toContain('dispatch preflight');

    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await row(page).scrollIntoViewIfNeeded();
    await page.screenshot({ path: shotPath('diagnostics-check', 'report', `dark-${lang}`) });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

test('the strict button sends the strict check and the last-check line says so', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'ibSent', sent);
    const dispatch = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return dispatch(action);
    };
  });

  await row(page).getByRole('button', { name: WORDS.en.strict, exact: true }).click();
  await expect(lines(page)).toHaveCount(3);
  await expect(lines(page).nth(0)).toContainText('checked strictly');
  await expect(row(page).getByRole('status')).toContainText('every model strictly');

  await row(page).getByRole('button', { name: WORDS.en.run, exact: true }).click();
  await expect(lines(page).nth(0)).not.toContainText('checked strictly');
  await expect(row(page).getByRole('status')).not.toContainText('every model strictly');
  const sent = await page.evaluate((): unknown => Reflect.get(window, 'ibSent'));
  expect(sent).toEqual([
    { action: 'preflight', model: null, strict: true },
    { action: 'preflight', model: null, strict: false },
  ]);
});

test('the report is still there when the person comes back to Settings', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await row(page).getByRole('button', { name: WORDS.en.run, exact: true }).click();
  await expect(lines(page)).toHaveCount(3);
  const stamp = await row(page).getByRole('status').locator('span').first().innerText();

  await page.evaluate(() => {
    window.location.hash = '#/models';
  });
  await expect(page.getByRole('heading', { level: 1, name: 'Models' })).toBeVisible();
  await page.evaluate(() => {
    window.location.hash = '#/settings';
  });
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();

  await expect(lines(page)).toHaveCount(3);
  await expect(row(page).getByRole('status').locator('span').first()).toHaveText(stamp);
});

test('a catalog with no model reports the service\'s one line', async ({ page }) => {
  await open(page, 'scenario=empty&lang=en');
  await row(page).getByRole('button', { name: WORDS.en.run, exact: true }).click();

  await expect(lines(page)).toHaveCount(1);
  await expect(lines(page).nth(0)).toContainText(WORDS.en.fix);
  await expect(lines(page).nth(0)).toContainText('Add at least one model before checking or starting a runtime.');
});

test('a refused check is said in words and shows no report', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await refuseNext(page, 'The background service is not allowed to do this.', 'rejection');
  await row(page).getByRole('button', { name: WORDS.en.run, exact: true }).click();

  await expect(row(page)).toContainText('The check could not run: The background service is not allowed to do this.');
  await expect(lines(page)).toHaveCount(0);
  await expect(row(page).getByRole('button', { name: WORDS.en.run, exact: true })).toBeEnabled();
});
