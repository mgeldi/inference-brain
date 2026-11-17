import { copyFileSync, mkdirSync } from 'node:fs';
import { basename, resolve } from 'node:path';

import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The model page of one row of every engine, over the knobs the library says each engine declares
// (`wire/engine-previews.json`, `?engine=<kind>`): the memory is a slider that moves on every one of
// them, the thinking is a control where the engine has a start setting for it and says why where it
// has none, Edge0 has the same working images switch as Strata and llama.cpp (its reader runs on the
// processor), PolyStrata reads no images, and nothing that could work is greyed out. Screenshots go to
// target/desktop-shots/model-detail-every-engine/ (`<engine>-<view>-<lang>.png`), and to the folder
// IB_EXTRA_SHOTS names, when it is set.

const MODEL = 'aster-35b-a3b';

interface Expectation {
  readonly engine: string;
  /** The memory the library's row has, as the slider's value says it. */
  readonly memory: string;
  /** The choices of the thinking in English, or `null` for an engine with no start setting. */
  readonly thinking: readonly string[] | null;
}

const ENGINES: readonly Expectation[] = [
  { engine: 'llama-cpp', memory: '256K', thinking: ['Off', 'Short', 'Thorough'] },
  { engine: 'vllm', memory: '8K', thinking: ['Off', 'On'] },
  { engine: 'ninfer', memory: '8K', thinking: ['Off', 'Short', 'Thorough'] },
  { engine: 'freetoken', memory: '8K', thinking: null },
  { engine: 'strata', memory: '256K', thinking: ['Off', 'Short', 'Thorough'] },
  { engine: 'polystrata', memory: '128K', thinking: ['Off', 'Short', 'Thorough'] },
  { engine: 'edge0', memory: '128K', thinking: ['Off', 'Short', 'Thorough'] },
];

async function open(page: Page, engine: string, lang: 'en' | 'de', view: 'simple' | 'expert'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  // llama.cpp is the scenario's own row and Strata has a fixture of its own (`?engine=strata-bare`).
  const row = engine === 'llama-cpp' ? '' : `&engine=${engine === 'strata' ? 'strata-bare' : engine}`;
  const mode = view === 'expert' ? '&mode=expert' : '';
  await page.goto(`/?scenario=ready${row}&lang=${lang}&theme=dark${mode}#/models/${MODEL}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await settled(page);
}

const memory = (page: Page): Locator => page.locator('#md-context');
const thinking = (page: Page): Locator => page.locator('#md-thinking');
const vision = (page: Page): Locator => page.locator('#md-vision');

async function shoot(page: Page, engine: string, name: string): Promise<void> {
  const path = shotPath('model-detail-every-engine', engine, name);
  await page.screenshot({ path });
  const extra = process.env.IB_EXTRA_SHOTS;
  if (extra !== undefined && extra !== '') {
    mkdirSync(resolve(extra), { recursive: true });
    copyFileSync(path, resolve(extra, basename(path)));
  }
}

for (const lang of ['en', 'de'] as const) {
  for (const expected of ENGINES) {
    test(`${expected.engine} in ${lang}: a memory slider that moves, and a thinking control that matches the engine`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, expected.engine, lang, 'simple');
      // The memory is a slider that moves and the page does not say the engine offers no setting.
      await expect(memory(page).getByRole('slider')).toBeEnabled();
      await expect(memory(page)).not.toContainText(lang === 'en' ? 'does not offer a memory setting' : 'keine Gedächtnis-Einstellung');
      await expect(memory(page).locator('b').first()).toHaveText(expected.memory);
      if (expected.thinking === null) {
        await expect(thinking(page).getByRole('radio')).toHaveCount(0);
        await expect(thinking(page)).toContainText(lang === 'en' ? 'FreeToken has no thinking setting at start' : 'FreeToken hat beim Start keine Einstellung');
      } else if (lang === 'en') {
        const radios = thinking(page).getByRole('radio');
        await expect(radios).toHaveText(expected.thinking);
        for (const radio of await radios.all()) await expect(radio).toBeEnabled();
      }
      if (expected.engine === 'edge0') {
        // A working switch, off, with the reader file to fetch, and the line of a reader on the processor.
        await expect(vision(page).getByRole('switch')).toBeEnabled();
        await expect(vision(page).getByRole('switch')).not.toBeChecked();
        await expect(vision(page)).toContainText(
          lang === 'en'
            ? 'Off. Switching on fetches the picture reader (865.5 MB); it runs on the processor and takes no GPU memory.'
            : 'Aus. Beim Einschalten wird der Bildleser geladen (865,5 MB); er läuft auf dem Prozessor und braucht keinen GPU-Speicher.',
        );
        await expect(vision(page)).not.toContainText(lang === 'en' ? 'does not read images' : 'liest keine Bilder');
      }
      if (expected.engine === 'polystrata') {
        await expect(vision(page)).toContainText(lang === 'en' ? 'This engine does not read images.' : 'Diese Engine liest keine Bilder.');
        await expect(vision(page).getByRole('switch')).toHaveCount(0);
      }
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await shoot(page, expected.engine, `simple-${lang}`);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }

  test(`the Expert view of an Edge0 row in ${lang} names the memory and the thinking it can set, and says what the images switch says`, async ({ page }) => {
    await open(page, 'edge0', lang, 'expert');
    await expect(page.locator('#md-profile')).toBeVisible();
    // The engine's typed table has no setting for images; the row is still the switch's, not "no such setting".
    await expect(page.locator('#md-x-vision')).toContainText(lang === 'en' ? 'Off' : 'Aus');
    await expect(page.locator('#md-x-vision')).not.toContainText(lang === 'en' ? 'no such setting' : 'keine Einstellung');
    await shoot(page, 'edge0', `expert-${lang}`);
  });
}

test('a memory chosen on an Edge0 row is the edit that is staged, and the apply bar offers it', async ({ page }) => {
  await open(page, 'edge0', 'en', 'simple');
  const slider = memory(page).getByRole('slider');
  await slider.focus();
  await page.keyboard.press('ArrowDown');
  await expect(memory(page).locator('b').first()).not.toHaveText('128K');
  await expect(page.locator('#md-bar')).toBeVisible();
});

test('the thinking chosen on a vLLM row is the edit that is staged', async ({ page }) => {
  await open(page, 'vllm', 'en', 'simple');
  await thinking(page).getByRole('radio', { name: 'Off' }).click();
  await expect(thinking(page).getByRole('radio', { name: 'Off', checked: true })).toBeVisible();
  await expect(page.locator('#md-bar')).toBeVisible();
});
