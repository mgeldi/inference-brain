import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, push, ready, seriousViolations, settled } from './helpers.ts';

// Task UI5 on the model page and on a crash.
//
//  F5 — the head of the model page starts the model: "Start" when nothing runs, "Switch to this
//       model" when another one does, "Save and start" when an edit is staged, nothing when this
//       model runs, and the in-flight word while the start is going through. The button runs the
//       start the start page and the Models list run (the memory check in front of it), so what the
//       page sends is the same `control` the list sends.
//  F6 — a save whose preview reports a lift that changes nothing (`from: []`, `to: []`) is saved
//       straight away: the "arguments change once" question is asked only when the arguments change.
//  F4 — a crash the person can read: the "Why?" of the start page, of a toast and of Activity's crash
//       row opens the window's dialog, which names the cause the backend's lines tell and offers the
//       folder they sit in.
//
// Fixture build, headless Chromium, nothing on the daemon. Review screenshots for the visual pass go
// to `target/agent/shots/` at 1280 x 860, dark, in English and in German.

const RUNNING = 'aster-35b-a3b';
const OTHER = 'borealis-27b';
/** A fixture row with no raw arguments, whose typed cache edit reports a lift that changes nothing. */
const NO_ARGS = 'dune-scout-17b';
/** A fixture row that carries the cache precision as raw arguments: a real one-time change. */
const LIFTS = 'gale-code-24b';

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

/** The path of a review screenshot of this task; the directory is made. */
function agentShot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `${name}.png`);
}

async function open(page: Page, query: string, key: string, hash = `#/models/${key}`): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark${hash}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

/** The model page, once its preview has answered. */
async function openModel(page: Page, query: string, key: string): Promise<void> {
  await open(page, query, key);
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

const bar = (page: Page): Locator => page.locator('#md-bar');
const applyButton = (page: Page): Locator => bar(page).getByRole('button').last();
const preset = (page: Page): Locator => page.locator('#md-preset');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');
const liftDialog = (page: Page): Locator => page.getByRole('dialog', { name: 'The arguments of this model change once' });
const crashDialog = (page: Page): Locator => page.getByRole('dialog', { name: /The crash of|Absturz/ });
const startButton = (page: Page, label: RegExp): Locator => page.getByRole('button', { name: label });

test('the head starts a model that does not run, in the words of the page', async ({ page }) => {
  await openModel(page, 'scenario=sleeping&lang=en', RUNNING);

  // The state line speaks of the sleep, and the head offers the start of the model it is about.
  await expect(page.getByText('Sleeping').first()).toBeVisible();
  await expect(startButton(page, /^Start$/)).toBeVisible();
  await expect(startButton(page, /^Switch to this model$/)).toHaveCount(0);
});

test('a model that runs has no start in its head: the state line says it runs', async ({ page }) => {
  await openModel(page, 'scenario=resident&lang=en', RUNNING);

  await expect(startButton(page, /^Start$/)).toHaveCount(0);
  await expect(page.getByRole('main').getByRole('button', { name: 'Unload' })).toBeVisible();
});

test('when another model runs the head asks to switch to this one', async ({ page }) => {
  await openModel(page, 'scenario=resident&lang=en', OTHER);

  await expect(startButton(page, /^Switch to this model$/)).toBeVisible();
});

test('Start runs the page’s own start: the head says Starting, the page sends the control, and the model ends up running', async ({ page }) => {
  await openModel(page, 'scenario=sleeping&lang=en', RUNNING);

  // "Starting" can be a short state under a loaded run: a recorder notes every moment a button
  // reads it, so the test proves the head said it without racing the poll for it.
  await page.evaluate(() => {
    const seen: string[] = [];
    Reflect.set(window, 'startingSeen', seen);
    const note = (): void => {
      for (const button of document.querySelectorAll('button')) {
        if (button.textContent.trim() === 'Starting') seen.push('Starting');
      }
    };
    new MutationObserver(note).observe(document.body, { subtree: true, childList: true, characterData: true });
  });
  await startButton(page, /^Start$/).click();
  await expect.poll(() => page.evaluate(() => (Reflect.get(window, 'startingSeen') as string[]).length)).toBeGreaterThan(0);
  expect(await calls(page)).toContain('dispatch control');
  await expect(page.getByText('Ready').first()).toBeVisible({ timeout: 8_000 });
  await settled(page);
  expect(await seriousViolations(page)).toEqual([]);
});

test('a staged edit makes the head say Save and start, and the save goes before the start', async ({ page }) => {
  await openModel(page, 'scenario=sleeping&lang=en', RUNNING);

  await preset(page).getByRole('radio', { name: 'Speed' }).click();
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await expect(startButton(page, /^Save and start$/)).toBeVisible();

  await startButton(page, /^Save and start$/).click();
  const sent = await calls(page);
  expect(sent.indexOf('dispatch edit_model')).toBeGreaterThan(-1);
  expect(sent.indexOf('dispatch control')).toBeGreaterThan(sent.indexOf('dispatch edit_model'));
  await expect(page.getByText('Ready').first()).toBeVisible({ timeout: 8_000 });
});

test('a save that changes no argument is saved without a question', async ({ page }) => {
  // `?gpu=96` so the row fits the card the page judges against: the bar may save.
  await openModel(page, 'scenario=sleeping&lang=en&gpu=96', NO_ARGS);

  await preset(page).getByRole('radio', { name: 'Speed' }).click();
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await expect(applyButton(page)).toBeEnabled();
  await applyButton(page).click();

  await expect(liftDialog(page)).toHaveCount(0);
  expect(await calls(page)).toContain('dispatch edit_model');
  await expect(toasts(page).filter({ hasText: 'Settings saved' })).toBeVisible();
});

test('a save that does change the arguments is still asked about first', async ({ page }) => {
  await openModel(page, 'scenario=resident&lang=en', LIFTS);

  await preset(page).getByRole('radio', { name: 'Balanced' }).click();
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await applyButton(page).click();

  const dialog = liftDialog(page);
  await expect(dialog).toBeVisible();
  expect(await calls(page)).not.toContain('dispatch edit_model');
  await expect(dialog.getByRole('group', { name: 'Before' })).toContainText('--jinja');
  await expect(dialog.getByRole('group', { name: 'After' })).toContainText('--jinja');
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toBeHidden();
});

test('the start page asks why the model stopped, and the dialog names the cause its lines tell', async ({ page }) => {
  await open(page, 'scenario=failed&lang=en', RUNNING, '#/');

  await expect(page.getByText('The model stopped unexpectedly and stayed stopped.')).toBeVisible();
  await page.getByRole('button', { name: 'Why?' }).click();

  const dialog = crashDialog(page);
  await expect(dialog).toBeVisible();
  await expect(dialog).toHaveAccessibleName('The crash of Aster 35B-A3B');
  await expect(dialog.getByText('this model file has no MTP head')).toBeVisible();
  const lines = dialog.locator('pre');
  await expect(lines).toContainText('does not contain MTP layers');
  await expect(lines).toContainText('main: exiting');
  expect(await lines.evaluate((node) => getComputedStyle(node).fontFamily)).toContain('mono');
  expect(await lines.evaluate((node) => getComputedStyle(node).overflowY)).toBe('auto');

  await settled(page);
  expect(await seriousViolations(page)).toEqual([]);
  expect(await overflow(page)).toBe(0);
  // The dialog's own close (its icon door and its footer button share the word, so the keyboard closes it).
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
});

for (const lang of ['en', 'de'] as const) {
  test(`a memory the card had no room for is said at once, and the dialog starts with a smaller one (${lang})`, async ({ page }) => {
    await open(page, `scenario=failed&lang=${lang}`, RUNNING, '#/');
    await page.evaluate(async (key) => {
      const api = Reflect.get(window, 'ibFixture') as {
        dashboard: () => Promise<{ status: Record<string, unknown>; models: { models: { key: string; context: number }[] } }>;
        push: (event: unknown) => void;
        dispatch: (action: { action: string }) => Promise<string>;
        sent?: object[];
      };
      const send = api.dispatch.bind(api);
      api.sent = [];
      api.dispatch = (action) => {
        api.sent?.push(action);
        return send(action);
      };
      const dashboard = structuredClone(await api.dashboard());
      const context = dashboard.models.models.find((row) => row.key === key)?.context ?? 0;
      dashboard.status.startup = {
        state: 'failed',
        elapsed_ms: 4000,
        deadline_exceeded: false,
        last_error: `${key} did not load: --max-context ${String(context)} needs 11725 MiB, 10774 MiB available; lower --max-context`,
      };
      api.push({ kind: 'dashboard', dashboard });
      api.push({ kind: 'notice', notice: { kind: 'model_stopped_from_outside', model: key } });
    }, RUNNING);

    const missing = lang === 'en' ? '951 MB were missing' : '951 MB fehlten';
    const toast = toasts(page).filter({ hasText: missing });
    await expect(toast).toContainText(lang === 'en' ? 'Aster 35B-A3B did not fit on the graphics card' : 'Aster 35B-A3B passte nicht auf die Grafikkarte');
    await expect(page.locator('main').getByText(missing)).toBeVisible();
    await toast.getByRole('button', { name: lang === 'en' ? 'Why?' : 'Warum?' }).click();

    const dialog = crashDialog(page);
    const start = dialog.getByRole('button', { name: lang === 'en' ? /^Start with \d+K$/ : /^Mit \d+K starten$/ });
    await expect(start).toBeVisible();
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    expect(await overflow(page)).toBe(0);
    await page.screenshot({ path: agentShot(`context-that-fits-${lang}`) });
    await start.click();
    await expect(dialog).toBeHidden({ timeout: 15_000 });
    const sent = await page.evaluate(() => (Reflect.get(window, 'ibFixture') as { sent: object[] }).sent);
    expect(sent).toMatchObject([
      { action: 'edit_model', key: RUNNING },
      { action: 'control', command: { action: 'start_model', model: RUNNING } },
    ]);
    expect(JSON.stringify(sent[0])).toMatch(/"context":\d+/);
  });
}

test('the dialog opens the crash folder through the shell', async ({ page }) => {
  await open(page, 'scenario=failed&lang=en', RUNNING, '#/');

  await page.getByRole('button', { name: 'Why?' }).click();
  const dialog = crashDialog(page);
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Open the crash folder' }).click();
  expect(await calls(page)).toContain('shell.openCrashFolder');
});

test('the toast of a model stopped outside asks why only where a crash folder can be read', async ({ page }) => {
  const notice = { kind: 'notice', notice: { kind: 'model_stopped_from_outside', model: 'aster-35b-a3b' } };

  await open(page, 'scenario=failed&lang=en', RUNNING, '#/');
  await push(page, notice);
  await expect(toasts(page).filter({ hasText: 'stopped unexpectedly and remains stopped' }).getByRole('button', { name: 'Why?' })).toBeVisible();

  // The same words over a scenario that names no crash folder: no question, because nothing can be read.
  await open(page, 'scenario=resident&lang=en', RUNNING, '#/');
  await push(page, notice);
  await expect(toasts(page).filter({ hasText: 'stopped unexpectedly and remains stopped' })).toBeVisible();
  await expect(toasts(page).getByRole('button', { name: 'Why?' })).toHaveCount(0);
});

test('Activity offers the reason on its crash row and on no other row', async ({ page }) => {
  await open(page, 'scenario=failed&lang=en', RUNNING, '#/activity');

  const row = page.locator('[data-event="error"]').filter({ hasText: 'Aster 35B-A3B stopped unexpectedly' });
  await expect(row.getByRole('button', { name: 'Why?: Aster 35B-A3B stopped unexpectedly' })).toBeVisible();
  // One question on the card: the crash row. Its name says which row it asks about.
  await expect(page.getByRole('button', { name: /^Why\?/ })).toHaveCount(1);

  await row.getByRole('button', { name: 'Why?: Aster 35B-A3B stopped unexpectedly' }).click();
  await expect(crashDialog(page)).toBeVisible();
});

test.describe('review screenshots at 1280 x 860, dark, English and German', () => {
  test.use({ viewport: { width: 1280, height: 860 } });

  for (const lang of ['en', 'de'] as const) {
    test(`the model page head with its start (${lang})`, async ({ page }) => {
      await openModel(page, `scenario=sleeping&lang=${lang}`, RUNNING);
      await settled(page);
      expect(await overflow(page)).toBe(0);
      await page.screenshot({ path: agentShot(`ui5-model-head-start-dark-${lang}`) });
    });

    test(`the crash dialog with the MTP cause (${lang})`, async ({ page }) => {
      await open(page, `scenario=failed&lang=${lang}`, RUNNING, '#/');
      await page.getByRole('button', { name: lang === 'de' ? /^Warum\?$/ : /^Why\?$/ }).click();
      await expect(crashDialog(page)).toBeVisible();
      await settled(page);
      expect(await overflow(page)).toBe(0);
      await page.screenshot({ path: agentShot(`ui5-crash-dialog-dark-${lang}`) });
    });
  }
});
