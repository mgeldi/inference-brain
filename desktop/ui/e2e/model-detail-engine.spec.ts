import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// The engine select of the model page (UI8): the Expert view lists every registered runtime that
// can read this model's file — managed, adopted, configured — each with its label and version; a
// runtime whose program is gone is listed disabled with "Program missing" / "Programm fehlt". The
// choice saves through `set_model_engine` behind its own confirm (the speed history starts fresh
// on the new engine), not through the staged bar; a model that runs moves to the new engine only
// after a restart the person confirms, in the bar's own restart words.

type Theme = (typeof THEMES)[number];

const MODEL = 'aster-35b-a3b';
const FORK = 'llama.cpp turboquant fork';
const BUILT = 'llama.cpp (b12359)';
const GONE = 'llama.cpp (b11574)';
const FORK_RE = new RegExp(FORK.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
const GONE_RE = new RegExp(GONE.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
/** Where the task's review screenshots go: target/agent/shots/ui8-*.png. */
const AGENT_SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}&mode=expert#/models/${MODEL}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await expect(page.locator('#md-engine')).toBeVisible();
}

const card = (page: Page): Locator => page.locator('#md-engine');
const select = (page: Page): Locator => card(page).getByRole('combobox', { name: 'Engine' });
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');
const dialog = (page: Page): Locator => page.getByRole('dialog');

/** Sends everything the page dispatches to `window.sent`, so that a test reads the action as it went out. */
async function record(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'sent', sent);
    const original = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return original(action);
    };
  });
}

function sent(page: Page): Promise<{ action: string; command?: { action: string }; key?: string; runtime?: string }[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'sent') as { action: string }[])]);
}

async function engineSwitches(page: Page): Promise<{ action: string; key?: string; runtime?: string }[]> {
  const all = await sent(page);
  return all.filter((action) => action.action === 'set_model_engine');
}

async function shoot(page: Page, name: string): Promise<void> {
  mkdirSync(AGENT_SHOTS, { recursive: true });
  await page.screenshot({ path: resolve(AGENT_SHOTS, `ui8-${name}.png`) });
}

test.describe('the select', () => {
  test('lists the runtimes that can read the file, with version, the current one, and the missing program disabled', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await expect(select(page)).toContainText(BUILT);
    await select(page).click();
    const options = page.getByRole('option');
    await expect(options.filter({ hasText: FORK })).toBeVisible();
    await expect(options.filter({ hasText: GONE })).toBeVisible();
    await expect(options.filter({ hasText: 'Program missing' })).toBeVisible();
    // Only the llama.cpp builds: the GGUF file is theirs to read; the other kinds are not offered.
    await expect(options.filter({ hasText: 'Strata' })).toHaveCount(0);
    await expect(options.filter({ hasText: 'NInfer' })).toHaveCount(0);
    await expect(options.filter({ hasText: 'FreeToken' })).toHaveCount(0);
    // The option names the runtime's own label; its version rides on the line.
    await expect(options.filter({ hasText: FORK })).toContainText('turboquant');
  });

  test('a missing program cannot be chosen and nothing is sent', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    await select(page).click();
    const gone = page.getByRole('option', { name: GONE_RE });
    await expect(gone).toContainText('Program missing');
    await gone.click({ force: true });
    await expect(dialog(page).filter({ hasText: 'Switch engine?' })).toHaveCount(0);
    expect(await engineSwitches(page)).toEqual([]);
  });
});

test.describe('the switch', () => {
  test('asks with its own confirm, saves through set_model_engine, and a running model is asked to restart', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    await select(page).click();
    await page.getByRole('option', { name: FORK_RE }).click();
    await expect(dialog(page)).toContainText(`Run this model on ${FORK}? Its speed history starts fresh on the new engine.`);
    await shoot(page, 'confirm-en');
    await dialog(page).getByRole('button', { name: 'Switch engine' }).click();
    expect(await engineSwitches(page)).toEqual([{ action: 'set_model_engine', key: MODEL, runtime: 'llama-cpp-turboquant' }]);
    // The model runs: the dialog that asks for the restart says the save, and asks in the bar's
    // restart words; a toast under the modal would be read by nobody. The page behind is modal-inert
    // while the dialog is open, so the moved row is read after the restart ends.
    await expect(dialog(page)).toContainText('The model is running');
    await expect(dialog(page)).toContainText('The engine is saved');
    await expect(dialog(page)).toContainText('restart');
    await shoot(page, 'restart-en');
    await dialog(page).getByRole('button', { name: 'Apply and restart' }).click();
    await expect(toasts(page).filter({ hasText: 'Settings applied' })).toBeVisible({ timeout: 10_000 });
    const controls = (await sent(page)).filter((action) => action.action === 'control');
    expect(controls).toEqual([{ action: 'control', command: { action: 'restart_if_current', model: MODEL } }]);
    // The row moved: the select names the fork, and the page's preview followed the new engine.
    await expect(select(page)).toContainText(FORK);
  });

  test('the bar shows none of it: the engine is not a staged edit', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    await select(page).click();
    await page.getByRole('option', { name: FORK_RE }).click();
    await dialog(page).getByRole('button', { name: 'Switch engine' }).click();
    await expect(dialog(page)).toContainText('The model is running');
    await dialog(page).getByRole('button', { name: 'Not now' }).click();
    expect((await sent(page)).filter((action) => action.action === 'edit_model' || action.action === 'apply_profile_edits')).toEqual([]);
  });

  test('a model that does not run gets the saved toast and asks for no restart', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=resident&theme=dark&lang=en&mode=expert#/models/dune-scout-17b');
    await ready(page);
    await expect(page.locator('#md-engine')).toBeVisible();
    await record(page);
    await select(page).click();
    await page.getByRole('option', { name: FORK_RE }).click();
    await dialog(page).getByRole('button', { name: 'Switch engine' }).click();
    await expect(toasts(page).filter({ hasText: 'Engine saved' })).toBeVisible();
    expect((await sent(page)).filter((action) => action.action === 'control')).toEqual([]);
    await expect(select(page)).toContainText(FORK);
  });

  test('a refusal lands in a toast in the service words', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    // The UI disables the missing program, so the shell's refusal is scripted for the fork: the
    // page shows its words and keeps the row where it was.
    await page.evaluate(() => {
      const probe = Reflect.get(window, 'ibFixture') as { refuseNext: (r: { words: string; how: 'rejection' | 'job' }) => void };
      probe.refuseNext({ words: 'runtime `gone` is not registered', how: 'job' });
    });
    await select(page).click();
    await page.getByRole('option', { name: FORK_RE }).click();
    await dialog(page).getByRole('button', { name: 'Switch engine' }).click();
    // A refusal is a bad toast: it carries the alert role.
    await expect(page.getByRole('alert').filter({ hasText: 'did not switch' })).toBeVisible();
    await expect(page.getByRole('alert').filter({ hasText: 'runtime `gone` is not registered' })).toBeVisible();
    expect(await engineSwitches(page)).toEqual([{ action: 'set_model_engine', key: MODEL, runtime: 'llama-cpp-turboquant' }]);
    await expect(select(page)).toContainText(BUILT);
  });
});

for (const lang of LANGS.filter((code) => code !== 'xx')) {
  test(`the words in ${lang}: the confirm names the fresh history, a missing program is named`, async ({ page }) => {
    await open(page, `scenario=resident&lang=${lang}`);
    await record(page);
    await select(page).click();
    await expect(page.getByRole('option', { name: GONE_RE })).toContainText(lang === 'de' ? 'Programm fehlt' : 'Program missing');
    await page.keyboard.press('Escape');
    await select(page).click();
    await page.getByRole('option', { name: FORK_RE }).click();
    const expected = lang === 'de'
      ? `Dieses Modell mit ${FORK} ausführen? Die Tempo-Historie beginnt mit der neuen Engine von vorn.`
      : `Run this model on ${FORK}? Its speed history starts fresh on the new engine.`;
    await expect(dialog(page)).toContainText(expected);
    await dialog(page).getByRole('button', { name: lang === 'de' ? 'Abbrechen' : 'Cancel' }).click();
    expect(await sent(page)).toEqual([]);
  });
}

test('the review shots: 1280 x 860 dark, the select open and the confirm, in en and de', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await page.setViewportSize({ width: 1280, height: 860 });
  for (const lang of ['en', 'de'] as const) {
    await open(page, `scenario=resident&lang=${lang}`);
    await select(page).click();
    await settled(page);
    await shoot(page, `select-open-${lang}`);
    await page.keyboard.press('Escape');
    await select(page).click();
    await page.getByRole('option', { name: FORK_RE }).click();
    await expect(dialog(page)).toBeVisible();
    await settled(page);
    await shoot(page, `confirm-${lang}`);
    await dialog(page).getByRole('button', { name: lang === 'de' ? 'Abbrechen' : 'Cancel' }).click();
    // The scan reads the settled page: a dialog still fading out has text below its contrast.
    await expect(dialog(page)).toHaveCount(0);
    await settled(page);
    // At the shot viewport: nothing overflows and the accessibility scan stays clean.
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
  }
  await expect(card(page)).toContainText('Ein Wechsel der Engine');
  expect(seen.problems.filter((line) => !line.includes('favicon'))).toEqual([]);
  expect(seen.foreign).toEqual([]);
});
