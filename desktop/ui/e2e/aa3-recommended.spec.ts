// Task AA3: the Models screen sorted "Empfohlen" ("Recommended") — the model this PC runs well comes
// first, and the largest of them above the others. Fixture mode, headless Chromium at the brief's
// 1280 x 860, dark, German (and English for the words). Nothing here reaches the network, the daemon
// or port 8081.
//
//   A1  the sort menu lists eight orders (MS1 added the two speed orders) and explains each of them
//       in one line
//   A2  the fixture's own order under "Empfohlen": the model that runs well here leads, and the rest
//       keep the order "Passform" gives them today
//   A3  the rule the owner asked for: a bigger model that runs on the card and the memory at 40
//       tokens per second stands above a small one that answers at 120, and a big one at 8 is not
//       recommended; with no measurement, the tier the catalog names answers; no parameters is the
//       smallest of all
//   A4  the order a person chose is kept as the other choices are
//
// The brief's shots go to `target/agent/shots/aa3-<name>.png`.

import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

/** The brief's shot: `target/agent/shots/aa3-<name>.png`. */
async function shot(page: Page, name: string): Promise<void> {
  await page.screenshot({ path: resolve(SHOTS, `aa3-${name}.png`) });
}

test.use({ viewport: { width: 1280, height: 860 } });

const WORDS = {
  en: {
    sort: 'Sort order',
    recommended: 'Recommended',
    fit: 'Sorted by what fits',
    decode: 'Sorted by decode speed',
    prompt: 'Sorted by prompt speed',
    name: 'Sorted by name',
    size: 'Sorted by size',
    newest: 'Newest first',
    oldest: 'Oldest first',
    // The menu's foot note for the order a person is on: its name, and the one line that explains it.
    note: {
      recommended: 'Recommended: The largest models that run smoothly here, first',
      fit: 'Sorted by what fits: What runs here first, then by fit; within a group the most parameters first, then the larger file',
      oldest: 'Oldest first: By the date the file arrived, oldest first',
    },
  },
  de: {
    sort: 'Sortierung',
    recommended: 'Empfohlen',
    fit: 'Sortiert danach, was passt',
    decode: 'Sortiert nach Antworttempo',
    prompt: 'Sortiert nach Prompt-Tempo',
    name: 'Sortiert nach Name',
    size: 'Sortiert nach Größe',
    newest: 'Neueste zuerst',
    oldest: 'Älteste zuerst',
    note: {
      recommended: 'Empfohlen: Die größten Modelle, die hier flüssig laufen, zuerst',
      fit: 'Sortiert danach, was passt: Erst, was hier läuft, danach, wie gut es passt; innerhalb einer Gruppe die meisten Parameter zuerst, dann die größere Datei',
      oldest: 'Älteste zuerst: Nach dem Tag, an dem die Datei auf diesen PC kam, älteste zuerst',
    },
  },
} as const;

/** The note as the DOM holds it: the colon and space after the label are drawn by CSS (`::after`). */
const asText = (line: string): string => line.replace(': ', '');

const sortSelect = (page: Page, label: string): Locator => page.getByRole('combobox', { name: label });
const rows = (page: Page): Locator => page.locator('table').getByRole('row').filter({ has: page.getByRole('cell') });
const cards = (page: Page): Locator => page.getByRole('main').getByRole('list').first().getByRole('listitem');

/** The models of the list view, in the order the page shows them. */
async function listedModels(page: Page): Promise<string[]> {
  return rows(page).evaluateAll((all) => all.map((row) => (row.querySelector('button')?.textContent ?? '').trim()));
}

/** The models on the cards, in the order the page shows them. */
async function cardModels(page: Page): Promise<string[]> {
  return cards(page).getByRole('heading', { level: 3 }).allTextContents();
}

/** Opens a fixture page in dark mode and waits until it has drawn. */
async function open(page: Page, query: string, route: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#${route}`);
  await ready(page);
}

/** The dashboard the fixture serves now, with `changes` in the named rows, pushed as a poll would. */
async function publish(page: Page, changes: Readonly<Record<string, Record<string, unknown>>>): Promise<void> {
  await page.evaluate(async (what) => {
    const api = Reflect.get(window, 'ibFixture') as {
      dashboard: () => Promise<{ models: { models: ({ key: string } & Record<string, unknown>)[] } }>;
      push: (event: unknown) => void;
    };
    const dashboard = await api.dashboard();
    const models = dashboard.models.models.map((row) => (row.key in what ? { ...row, ...what[row.key] } : row));
    api.push({ kind: 'dashboard', dashboard: { ...dashboard, models: { ...dashboard.models, models } } });
  }, changes);
}

/** 21913 + 4096 + 2048 = 28057 MiB, all of it on the card. */
const ON_CARD = { weights_gpu_mib: 21913, weights_ram_mib: 0, kv_mib: 4096, projector_mib: 0, overhead_mib: 2048 };
/** The card's cache and allowance, and 76 GiB of weights in system memory. */
const CARD_AND_MEMORY = { weights_gpu_mib: 24576, weights_ram_mib: 77824, kv_mib: 1024, projector_mib: 0, overhead_mib: 6144 };

/** The model history of a row, measured on this PC at `decode` tokens per second. */
function history(decode: number): Record<string, unknown> {
  return {
    status: 'measured',
    history: { decode_tps: decode },
  };
}

// --- A1: the menu, one line of explanation for the order a person is on -------------------------------

for (const lang of ['en', 'de'] as const) {
  test(`A1: the sort menu lists eight orders and explains each in one line, in ${lang}`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`, '/models');
    const note = page.getByRole('listbox').getByRole('none').last();

    // The order of a new install is the recommended one, and the control says so.
    await expect(sortSelect(page, words.sort)).toContainText(words.recommended);
    await sortSelect(page, words.sort).click();
    // Eight orders, the recommended one first; the menu's one line explains the order a person is on.
    expect(await page.getByRole('option').allTextContents()).toEqual([
      words.recommended,
      words.fit,
      words.decode,
      words.prompt,
      words.name,
      words.size,
      words.newest,
      words.oldest,
    ]);
    await expect(note).toHaveText(asText(words.note.recommended));
    // Arrowing to another order moves that line with it: every order is explained, in one line.
    await page.keyboard.press('ArrowDown');
    await expect(note).toHaveText(asText(words.note.fit));
    await page.keyboard.press('End');
    await expect(note).toHaveText(asText(words.note.oldest));
    // The menu's box: inside the window on every side, and its one line drawn whole (a foot note
    // that is cut off, or a panel that runs off the screen, is a visible fault the shots cannot show
    // to a reader whose model has no image input — so the page is measured here).
    const panel = await page.getByRole('listbox').boundingBox();
    const viewport = page.viewportSize();
    expect(panel).not.toBeNull();
    expect(viewport).not.toBeNull();
    if (panel !== null && viewport !== null) {
      expect(panel.x).toBeGreaterThanOrEqual(0);
      expect(panel.y).toBeGreaterThanOrEqual(0);
      expect(panel.x + panel.width).toBeLessThanOrEqual(viewport.width + 1);
      expect(panel.y + panel.height).toBeLessThanOrEqual(viewport.height + 1);
    }
    const cut = await note.evaluateAll((lines) =>
      lines
        .filter((line) => {
          const box = line.getBoundingClientRect();
          return box.width > 0 && (line.scrollWidth > Math.ceil(box.width) + 1 || line.scrollHeight > Math.ceil(box.height) + 1);
        })
        .map((line) => line.textContent.slice(0, 40)),
    );
    expect(cut).toEqual([]);
    if (lang === 'de') {
      await page.keyboard.press('Home');
      await settled(page);
      await shot(page, 'sort-menu-de');
    }
    // The open menu is the widest thing on the page at this width: it may not overflow the window.
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('listbox')).toHaveCount(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

// --- A2: the fixture's own order ---------------------------------------------------------------------

test('A2: the fixture under "Empfohlen" leads with the model that runs well here, and the rest keep the fit order', async ({ page, baseURL }) => {
  const words = WORDS.de;
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=de&view=list', '/models');

  // Swift (the model that runs and the pair the library recommends: 117 tokens per second measured on
  // this PC) and Aster (the daemon's verdict is `gpu`, 128 tokens per second) run well here, Swift
  // first as the model that runs. Halo fits the card too, with no measured speed, so it follows Aster.
  // The two other rows in system memory answer `medium`, under the 15 tokens per second this order asks
  // for; the rest have no verdict, no file, no engine, or are past the card. The two in system memory
  // stand by their total parameters (MS1): Ember 235 billion, Dune Scout 109.
  const recommended = [
    'Swift 1.5 IQ3_S',
    'Aster 35B-A3B',
    'Halo E4B',
    'Ember Flash',
    'Dune Scout 17B-16E',
    'Borealis 27B',
    'Gale Code 24B',
    'Cinder 27B',
    'Fjord 120B',
  ];
  await expect.poll(() => listedModels(page)).toEqual(recommended);

  // The same rows under "Passform" come out the same way in this scenario: the model that runs is the
  // model this order puts on top.
  await sortSelect(page, words.sort).click();
  await page.getByRole('option', { name: words.fit, exact: true }).click();
  await expect.poll(() => listedModels(page)).toEqual(recommended);

  // The cards, on the recommended order: the shot the brief names.
  await sortSelect(page, words.sort).click();
  await page.getByRole('option', { name: words.recommended, exact: true }).click();
  await page.getByRole('radio', { name: 'Karten' }).click();
  await expect(cards(page)).toHaveCount(9);
  await expect.poll(() => cardModels(page)).toEqual(recommended);
  await settled(page);
  await shot(page, 'models-empfohlen-de');

  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

// --- A3: the rule the owner asked for ----------------------------------------------------------------

test('A3: the big model that runs on the card and the memory at 40 tokens per second stands above the small one at 120', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=de&view=list', '/models');

  // Ember (the card and system memory, measured at 40) runs well and is the larger model — 235
  // billion parameters in total, against Swift's 177 and Aster's 35 — so it leads them; Swift (117
  // tokens per second) leads Aster (the card alone, 120 tokens per second) by its size. Dune
  // (17 active) measured 8: under the bar, so it is not recommended and keeps the fit order.
  await publish(page, {
    'ember-flash': { fit: { verdict: 'system_memory', split: CARD_AND_MEMORY }, active_parameters_b: 12, speed_tier: 'fast', performance_history: history(40) },
    'aster-35b-a3b': { fit: { verdict: 'gpu', split: ON_CARD }, active_parameters_b: 3, speed_tier: 'very-fast', performance_history: history(120) },
    'dune-scout-17b': { fit: { verdict: 'system_memory', split: CARD_AND_MEMORY }, active_parameters_b: 17, speed_tier: 'medium', performance_history: history(8) },
  });
  await expect.poll(() => listedModels(page).then((all) => all.slice(0, 3))).toEqual(['Ember Flash', 'Swift 1.5 IQ3_S', 'Aster 35B-A3B']);

  // Without a measurement the tier the catalog names answers: `fast` runs here, `medium` does not.
  // A row whose catalog names no parameters is the smallest of the group.
  await publish(page, {
    'borealis-27b': { fit: { verdict: 'gpu', split: ON_CARD }, active_parameters_b: null, speed_tier: 'fast', performance_history: null },
    'halo-e4b': { fit: { verdict: 'gpu', split: ON_CARD }, active_parameters_b: 8, speed_tier: 'medium', performance_history: null },
    'gale-code-24b': { artifact_available: true, availability: 'available', fit: { verdict: 'gpu', split: ON_CARD }, active_parameters_b: 8, speed_tier: 'fast', performance_history: null },
  });
  // The group, largest first: Ember (235 in total), Aster (35 in total), Gale (the catalog's 8 active:
  // its file is not here, so the daemon read no total), Borealis with no parameters at all. Behind
  // them the fit order as it stands with these verdicts: Halo's card verdict is `gpu` now (its tier
  // reads `medium`, under the bar, so it is not recommended), and Dune's is `system_memory`.
  await expect.poll(() => listedModels(page)).toEqual([
    'Ember Flash',
    'Swift 1.5 IQ3_S',
    'Aster 35B-A3B',
    'Gale Code 24B',
    'Borealis 27B',
    'Halo E4B',
    'Dune Scout 17B-16E',
    'Cinder 27B',
    'Fjord 120B',
  ]);

  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

// --- A4: the choice is kept like the others ------------------------------------------------------------

test('A4: the order a person chose is kept like the cards-or-list choice, and the page stands on it', async ({ page, baseURL }) => {
  const words = WORDS.de;
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=de', '/models');
  await page.evaluate(() => {
    (Reflect.get(window, 'ibFixture') as { calls: string[] }).calls.length = 0;
  });

  // A new install reads "Empfohlen". Choosing "Passform" writes the preference as the cards-or-list
  // toggle does: through the shell, with no visible action of its own.
  await expect(sortSelect(page, words.sort)).toContainText(words.recommended);
  await sortSelect(page, words.sort).click();
  await page.getByRole('option', { name: words.fit, exact: true }).click();
  await expect(sortSelect(page, words.sort)).toContainText(words.fit);
  expect(await calls(page)).toContain('prefs.set');
  expect(
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { prefs: { get: () => Promise<{ models_sort: string }> } };
      return (await api.prefs.get()).models_sort;
    }),
  ).toBe('fit');

  // The page stands on the kept order: the model that runs is on top, the two others that fit the
  // card follow it, and then the two rows in system memory, exactly as "Passform" lists them (the
  // larger of the two, Ember, first).
  await expect.poll(() => cardModels(page)).toEqual([
    'Swift 1.5 IQ3_S',
    'Aster 35B-A3B',
    'Halo E4B',
    'Ember Flash',
    'Dune Scout 17B-16E',
    'Borealis 27B',
    'Gale Code 24B',
    'Cinder 27B',
    'Fjord 120B',
  ]);

  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});
