import { copyFileSync, mkdirSync } from 'node:fs';
import { basename, resolve } from 'node:path';

import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Memory slider past 256K (the long-context work): a model with an extension offered has the
// stops 512K and 1M past a mark at the length it was trained for, labelled as extended, with who
// vouches for it in words; a model trained for 1M has the longer slider and nothing is marked; a
// model with nothing known past 256K ends there and says so; a row written by hand at 1M shows where
// it is and is not changed by opening the page. The fixture switches are `?reach=offered|native|
// unlisted|hand` over `?engine=` (`fixtureReach.ts`). Screenshots go to
// target/desktop-shots/model-detail-long-context/ (`<kind>-<lang>-<width>.png`), and to the folder
// IB_EXTRA_SHOTS names, when it is set.

const MODEL = 'aster-35b-a3b';

interface Kind {
  readonly id: string;
  /** The query of the fixture row. */
  readonly query: string;
  /** The memory the page opens at. */
  readonly memory: string;
  /** The last stop of the slider. */
  readonly last: string;
  /** Whether the slider has a mark and extended stops. */
  readonly zone: boolean;
}

const KINDS: readonly Kind[] = [
  { id: 'strata-offered', query: 'engine=strata-bare&reach=offered&gpu=64', memory: '256K', last: '1M', zone: true },
  { id: 'llama-offered', query: 'reach=offered', memory: '256K', last: '1M', zone: true },
  { id: 'native-1m', query: 'engine=polystrata&reach=native', memory: '128K', last: '1M', zone: false },
  { id: 'edge0-256k', query: 'engine=edge0&reach=unlisted', memory: '128K', last: '256K', zone: false },
  { id: 'strata-hand-1m', query: 'engine=strata-bare&reach=hand&gpu=64', memory: '1M', last: '1M', zone: true },
];

const WIDTHS = [
  { name: '1280', width: 1280, height: 800 },
  { name: '700', width: 700, height: 900 },
] as const;

async function open(page: Page, query: string, lang: 'en' | 'de', extra = ''): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&${query}&lang=${lang}&theme=dark${extra}#/models/${MODEL}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

const memory = (page: Page): Locator => page.locator('#md-context');
const slider = (page: Page): Locator => memory(page).getByRole('slider');
const value = (page: Page): Locator => memory(page).locator('b').first();
const bar = (page: Page): Locator => page.locator('#md-bar');
const applyButton = (page: Page): Locator => bar(page).getByRole('button').last();
const divider = (page: Page): Locator => memory(page).locator('[data-slider-divider]');

async function shoot(page: Page, kind: string, lang: string, size: string): Promise<void> {
  await settled(page);
  const path = shotPath('model-detail-long-context', kind, `${lang}-${size}`);
  await page.screenshot({ path });
  const extra = process.env.IB_EXTRA_SHOTS;
  if (extra !== undefined && extra !== '') {
    mkdirSync(resolve(extra), { recursive: true });
    copyFileSync(path, resolve(extra, basename(path)));
  }
}

interface Label {
  readonly text: string;
  readonly left: number;
  readonly right: number;
}

/** The text of every tick label and anchor under the slider, with the box the words really take (the labels are zero-width boxes the words overflow). */
async function labels(page: Page): Promise<readonly (readonly Label[])[]> {
  return page.evaluate(() => {
    const root = document.querySelector('#md-context');
    if (root === null) return [];
    return [...root.querySelectorAll('div[aria-hidden="true"]')].map((row) =>
      [...row.querySelectorAll('span')].flatMap((span) => {
        const range = document.createRange();
        range.selectNodeContents(span);
        const box = range.getBoundingClientRect();
        const text = span.textContent.trim();
        return text === '' ? [] : [{ text, left: box.left, right: box.right }];
      }),
    );
  });
}

/** The smallest gap between neighbouring words of one row of labels, in pixels. */
function tightest(row: readonly Label[]): number {
  const sorted = [...row].sort((a, b) => a.left - b.left);
  let gap = Number.POSITIVE_INFINITY;
  for (let index = 1; index < sorted.length; index += 1) {
    const before = sorted[index - 1];
    const after = sorted[index];
    if (before !== undefined && after !== undefined) gap = Math.min(gap, after.left - before.right);
  }
  return gap;
}

async function problems(page: Page): Promise<void> {
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
}

for (const lang of ['en', 'de'] as const) {
  for (const kind of KINDS) {
    for (const size of WIDTHS) {
      test(`${kind.id} in ${lang} at ${size.name} px: the stops, the words, no crowding`, async ({ page, baseURL }) => {
        await page.setViewportSize({ width: size.width, height: size.height });
        const seen = await watch(page, baseURL ?? '');
        await open(page, kind.query, lang);
        await expect(value(page)).toHaveText(kind.memory);
        // A row that is not changed by being looked at: no pending change, nothing to apply.
        await expect(applyButton(page)).toBeDisabled();
        // The last stop is the end of what the model is known to reach.
        await slider(page).focus();
        await page.keyboard.press('End');
        await expect(value(page)).toHaveText(kind.last);
        await expect(divider(page)).toHaveCount(kind.zone ? 1 : 0);
        const [ticks, anchors] = await labels(page);
        // Neighbouring words never touch, in the tick labels or under them (2 px of air at least).
        expect(tightest(ticks ?? []), `tick labels at ${size.name}`).toBeGreaterThanOrEqual(2);
        expect(tightest(anchors ?? []), `anchor words at ${size.name}`).toBeGreaterThanOrEqual(2);
        await problems(page);
        await shoot(page, kind.id, lang, size.name);
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }
}

// The narrowest window the app allows is 800 px (`minWidth` of the shell), and its large size (125 %)
// leaves 640 px of page: the stops and the words under them still have air between them.
for (const lang of ['en', 'de'] as const) {
  for (const kind of KINDS) {
    test(`${kind.id} in ${lang} in the narrowest window (800 px, large size): no word touches another`, async ({ page }) => {
      await page.setViewportSize({ width: 800, height: 800 });
      await open(page, kind.query, lang, '&size=large');
      await slider(page).focus();
      await page.keyboard.press('End');
      await expect(value(page)).toHaveText(kind.last);
      const [ticks, anchors] = await labels(page);
      expect(tightest(ticks ?? [])).toBeGreaterThanOrEqual(2);
      expect(tightest(anchors ?? [])).toBeGreaterThanOrEqual(2);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await shoot(page, kind.id, lang, '800-large');
    });
  }
}

test('a model with an extension: 512K and 1M past a mark, labelled, and the words say who vouches for it (Strata, English)', async ({ page }) => {
  await open(page, 'engine=strata-bare&reach=offered&gpu=64', 'en');
  await expect(slider(page)).toHaveAttribute('aria-valuetext', '256K tokens');
  // Keyboard steps land on stops: one step is 512K, the next 1M, the end is 1M.
  await slider(page).focus();
  await page.keyboard.press('ArrowRight');
  await expect(value(page)).toHaveText('512K');
  await expect(slider(page)).toHaveAttribute('aria-valuetext', '512K tokens, extended');
  await expect(memory(page)).toContainText('Its makers describe this extension (YaRN ×2).');
  await expect(memory(page)).toContainText('Past the 256K this model was trained for.');
  await page.keyboard.press('ArrowRight');
  await expect(value(page)).toHaveText('1M');
  await expect(memory(page)).toContainText('(YaRN ×4)');
  await expect(memory(page)).toContainText('Bookshelf');
  // The badge, and the setting that goes beside an extended size, once the preview of it is in.
  await expect(memory(page).getByText('Extended', { exact: true })).toBeVisible();
  await expect(memory(page)).toContainText('Also set: 32K of the memory cache stay on the GPU, the rest goes to system memory.');
  await expect(applyButton(page)).toBeEnabled();
  // Going back to the trained length takes the extension away again.
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowLeft');
  await expect(value(page)).toHaveText('256K');
  await expect(memory(page).getByText('Extended', { exact: true })).toHaveCount(0);
  await expect(memory(page)).not.toContainText('YaRN');
  await expect(applyButton(page)).toBeDisabled();
});

test('the information bubble says what the extension does and where it is described', async ({ page }) => {
  await open(page, 'engine=strata-bare&reach=offered', 'en');
  await memory(page).getByRole('button', { name: 'What is memory?' }).click();
  const bubble = page.getByText('The extension also changes answers slightly in short conversations.');
  await expect(bubble).toBeVisible();
  await expect(page.getByText('Source: https://example.org/docs/long-context')).toBeVisible();
});

test('the wording follows who vouches for the extension (llama.cpp: the model’s makers; measured on this PC class)', async ({ page }) => {
  await open(page, 'reach=offered', 'en');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(memory(page)).toContainText('Its makers describe this extension (YaRN ×4).');
  // Where the engine's own document is the one that speaks, the page says its makers call it experimental.
  await open(page, 'engine=strata-bare&reach=offered&basis=engine', 'en');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(memory(page)).toContainText('The engine’s makers describe this extension for this model (YaRN ×4) and call it experimental.');
  // A source that states no factor is not credited with one.
  await open(page, 'reach=offered&basis=derived', 'en');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(memory(page)).toContainText('Its makers describe this extension (YaRN; the makers state no factor, ×4 is worked out here).');
  await open(page, 'engine=strata-bare&reach=offered&basis=measured', 'de');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(memory(page)).toContainText('Mit diesem Modell und dieser Engine bis 1M gemessen (YaRN-Faktor ×4).');
});

test('a model that is itself trained for 1M has the longer slider and nothing is marked as extended', async ({ page }) => {
  await open(page, 'engine=polystrata&reach=native', 'en');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(value(page)).toHaveText('1M');
  await expect(slider(page)).toHaveAttribute('aria-valuetext', '1M tokens');
  await expect(memory(page).getByText('Extended', { exact: true })).toHaveCount(0);
  await expect(memory(page)).not.toContainText('YaRN');
  await expect(divider(page)).toHaveCount(0);
  await expect(memory(page)).toContainText('several books');
  // Nothing past what the model states: the one sentence says so.
  await expect(memory(page)).toContainText('A longer memory is not known to be supported for this model.');
});

test('a model with nothing known past 256K ends at 256K and says so once, at the end', async ({ page }) => {
  await open(page, 'engine=edge0&reach=unlisted', 'en');
  await expect(memory(page)).not.toContainText('not known to be supported');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(value(page)).toHaveText('256K');
  await expect(memory(page)).toContainText('A longer memory is not known to be supported for this model.');
  await expect(memory(page)).not.toContainText('512K');
  await expect(divider(page)).toHaveCount(0);
  await open(page, 'engine=edge0&reach=unlisted', 'de');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(memory(page)).toContainText('Ein längeres Gedächtnis ist für dieses Modell nicht belegt.');
});

test('an engine that cannot write the extension says it is the engine that offers none, where the model’s makers describe one', async ({ page }) => {
  await open(page, 'engine=edge0&reach=offered', 'en');
  await expect(memory(page)).not.toContainText('does not offer it');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(value(page)).toHaveText('256K');
  await expect(memory(page)).toContainText('A longer memory is described for this model, but this engine does not offer it.');
  await expect(memory(page)).not.toContainText('not known to be supported');
  await open(page, 'engine=edge0&reach=offered', 'de');
  await slider(page).focus();
  await page.keyboard.press('End');
  await expect(memory(page)).toContainText('Für dieses Modell ist ein längeres Gedächtnis beschrieben, aber diese Engine bietet es nicht an.');
});

test('a row written by hand at 1M shows where it is, extended, and opening the page changes nothing', async ({ page }) => {
  await open(page, 'engine=strata-bare&reach=hand&gpu=64', 'en');
  await expect(value(page)).toHaveText('1M');
  await expect(slider(page)).toHaveAttribute('aria-valuetext', '1M tokens, extended');
  await expect(memory(page).getByText('Extended', { exact: true })).toBeVisible();
  await expect(memory(page)).toContainText('(YaRN ×4)');
  await expect(bar(page)).toContainText('Nothing changed');
  await expect(applyButton(page)).toBeDisabled();
  await expect(divider(page)).toHaveCount(1);
});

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

interface Edit {
  readonly action: string;
  readonly fields?: { readonly context?: number; readonly args?: readonly string[]; readonly profile?: Record<string, unknown> };
}

function edits(page: Page): Promise<readonly Edit[]> {
  return page.evaluate(() => (Reflect.get(window, 'sent') as Edit[]).filter((action) => action.action === 'edit_model'));
}

test('moving to 512K and applying writes the rope fields, and moving back takes them out (Strata)', async ({ page }) => {
  await open(page, 'engine=strata-bare&reach=offered&gpu=64', 'en');
  await record(page);
  await slider(page).focus();
  await page.keyboard.press('ArrowRight');
  await expect(value(page)).toHaveText('512K');
  await expect(memory(page).getByText('Extended', { exact: true })).toBeVisible();
  await expect(bar(page)).toContainText('Memory');
  await applyButton(page).click();
  await expect(applyButton(page)).toBeDisabled();
  const first = (await edits(page)).at(-1);
  expect(first?.fields?.profile?.rope).toEqual({ scaling: 'yarn', scale: '2', original_context: 262144 });
  expect(first?.fields?.profile?.kv_resident).toBe(32768);
  expect(first?.fields?.context).toBe(524288);
  // The page now stands at 512K, saved, and the extension is the row's own.
  await expect(value(page)).toHaveText('512K');
  await expect(memory(page).getByText('Extended', { exact: true })).toBeVisible();
  // Back to 256K: the three rope fields leave the row, and nothing else of the extension is claimed.
  await slider(page).focus();
  await page.keyboard.press('ArrowLeft');
  await expect(value(page)).toHaveText('256K');
  await expect(memory(page).getByText('Extended', { exact: true })).toHaveCount(0);
  await applyButton(page).click();
  await expect(applyButton(page)).toBeDisabled();
  const second = (await edits(page)).at(-1);
  expect(second?.fields?.profile).toBeDefined();
  expect(second?.fields?.profile?.rope).toBeUndefined();
  expect(second?.fields?.context).toBe(262144);
});

test('a hand-written row taken back to 256K loses its rope words and keeps no stray argument', async ({ page }) => {
  await open(page, 'engine=strata-bare&reach=hand&gpu=64', 'en');
  await record(page);
  await slider(page).focus();
  // 1M is the end; 256K is two stops below.
  await page.keyboard.press('ArrowLeft');
  await page.keyboard.press('ArrowLeft');
  await expect(value(page)).toHaveText('256K');
  await expect(applyButton(page)).toBeEnabled();
  await applyButton(page).click();
  // The first move of a row that has its rope words as raw arguments shows the one-time change of them.
  const change = page.getByRole('dialog', { name: 'The arguments of this model change once' });
  await expect(change).toContainText('--rope-scaling yarn');
  await expect(change).toContainText('--yarn-orig-ctx 262144');
  await change.getByRole('button', { name: 'Save' }).click();
  await expect(applyButton(page)).toBeDisabled();
  const saved = (await edits(page)).at(-1);
  expect(saved?.fields?.profile?.rope).toBeUndefined();
  expect(saved?.fields?.args ?? []).toEqual([]);
  expect(saved?.fields?.context).toBe(262144);
});
