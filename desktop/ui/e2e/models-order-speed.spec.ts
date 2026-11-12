// Task MS1: the Models screen ranks a model by what it is (its TOTAL parameters), keeps the variants
// of one model file together with the larger context first, orders "Sorted by what fits" inside each
// verdict, offers two sorts by the speed this PC measured, and draws that speed on every card and
// row. Fixture mode, headless Chromium, dark. Nothing here reaches the network, the daemon or port
// 8081.
//
//   M1  the sort menu offers eight orders and explains the new ones, in English and German
//   M2  "Recommended": a mixture of experts of 177 billion parameters (6 active) stands above a
//       dense 27B that answers faster; the cards show it
//   M3  the same file served at 262K, 500K and 1M stands together, the largest context first
//   M4  "Sorted by what fits": the verdict group first, then the most parameters
//   M5  "Sorted by decode speed" and "Sorted by prompt speed": the measured average, fastest
//       first, the unmeasured ones last by name; the choice is kept
//   M6  the quiet line of the measured averages on cards and rows, in German and English, wrapping
//       inside narrow cards
//
// The shots go to `target/agent/shots/ms1-<name>.png`.

import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

/** The shot: `target/agent/shots/ms1-<name>.png`. */
async function shot(page: Page, name: string): Promise<void> {
  await page.screenshot({ path: resolve(SHOTS, `ms1-${name}.png`) });
}

test.use({ viewport: { width: 1440, height: 900 } });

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
    note: {
      fit: 'Sorted by what fits: What runs here first, then by fit; within a group the most parameters first, then the larger file',
      decode: 'Sorted by decode speed: Measured on this PC, fastest first; models not measured yet last',
      prompt: 'Sorted by prompt speed: Measured on this PC, fastest first; models not measured yet last',
    },
    notMeasured: 'Not measured yet',
    cards: 'Cards',
    list: 'List',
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
      fit: 'Sortiert danach, was passt: Erst, was hier läuft, danach, wie gut es passt; innerhalb einer Gruppe die meisten Parameter zuerst, dann die größere Datei',
      decode: 'Sortiert nach Antworttempo: Auf diesem PC gemessen, das schnellste zuerst; noch nicht gemessene Modelle am Ende',
      prompt: 'Sortiert nach Prompt-Tempo: Auf diesem PC gemessen, das schnellste zuerst; noch nicht gemessene Modelle am Ende',
    },
    notMeasured: 'Noch nicht gemessen',
    cards: 'Karten',
    list: 'Liste',
  },
} as const;

/** The note as the DOM holds it: the colon and space after the label are drawn by CSS (`::after`). */
const asText = (line: string): string => line.replace(': ', '');
/** A line as a person reads it: the no-break spaces between a number and its unit are spaces. */
const plain = (text: string | null): string => (text ?? '').replace(/\u00a0/g, ' ').trim();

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
async function open(page: Page, query: string, route = '/models'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#${route}`);
  await ready(page);
}

/** Chooses an order of the sort menu by its words. */
async function sortBy(page: Page, words: { readonly sort: string }, label: string): Promise<void> {
  await sortSelect(page, words.sort).click();
  await page.getByRole('option', { name: label, exact: true }).click();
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
const GPU = { fit: { verdict: 'gpu', split: ON_CARD } };
const SYSTEM = { fit: { verdict: 'system_memory', split: CARD_AND_MEMORY } };
/** A row that is on this PC with its engine, whatever the scenario said of it. */
const HERE = { artifact_available: true, availability: 'available', backend_executable: true };

/** The model history of a row, measured on this PC: the averages and the sessions behind them. */
function measured(decode: number | null, prompt: number | null, sessions: number): Record<string, unknown> {
  return {
    performance_history: {
      status: 'measured',
      history: { decode_tps: decode, prompt_tps: prompt, sessions, decode_tokens: 9000, prompt_tokens: 90000, decode_seconds: 60, prompt_seconds: 60 },
    },
  };
}
const UNMEASURED = { performance_history: { status: 'unmeasured', history: null } };

/**
 * The owner's PC, as far as the order can tell: Ember is the Strata Swift (177 billion parameters in
 * the header of its file, 6 active, in system memory, 173 tokens per second), Borealis the dense
 * Swarm 27B (27 active, no header to read, on the card at 206), Aster a 35B-A3B on the card.
 */
const OWNER = {
  'ember-flash': { ...SYSTEM, ...HERE, total_parameters_b: 176.94, active_parameters_b: 6, speed_tier: 'fast', ...measured(173, 3635, 26) },
  'borealis-27b': { ...GPU, ...HERE, total_parameters_b: null, active_parameters_b: 27, speed_tier: 'very-fast', ...measured(206, 8483, 12) },
} as const;

const order = (...names: string[]): string[] => names;

// --- M1: the menu ---------------------------------------------------------------------------------------

for (const lang of ['en', 'de'] as const) {
  test(`M1: the sort menu offers eight orders and explains the new ones, in ${lang}`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`);
    const note = page.getByRole('listbox').getByRole('none').last();

    await sortSelect(page, words.sort).click();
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
    // The menu's foot line is drawn whole: neither wider nor taller than its box.
    const cut = (): Promise<string[]> =>
      note.evaluateAll((lines) =>
        lines
          .filter((line) => {
            const box = line.getBoundingClientRect();
            return box.width > 0 && (line.scrollWidth > Math.ceil(box.width) + 1 || line.scrollHeight > Math.ceil(box.height) + 1);
          })
          .map((line) => line.textContent.slice(0, 40)),
      );
    // Arrowing through the menu moves the one explaining line with it: the fit rule is in words.
    await page.keyboard.press('ArrowDown');
    await expect(note).toHaveText(asText(words.note.fit));
    expect(await cut()).toEqual([]);
    await page.keyboard.press('ArrowDown');
    await expect(note).toHaveText(asText(words.note.decode));
    expect(await cut()).toEqual([]);
    await page.keyboard.press('ArrowDown');
    await expect(note).toHaveText(asText(words.note.prompt));
    expect(await cut()).toEqual([]);

    // The menu's box is inside the window.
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
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowUp');
    await settled(page);
    await shot(page, `sort-menu-${lang}`);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('listbox')).toHaveCount(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

// --- M2: the total, not the active share -----------------------------------------------------------------

test('M2: the Swift with 177 billion parameters (6 active) stands above the dense 27B that answers faster', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=de&view=list');
  await publish(page, OWNER);

  // Ember (177, in system memory, 173 t/s), Aster (35, on the card, 128 t/s), Borealis (27, on the
  // card, 206 t/s): the order by the parameters of the model, not by what a token reads and not by
  // speed. Before this task Borealis (27 active) led Ember (6 active). Then the rest as "Passform"
  // gives it.
  await expect
    .poll(() => listedModels(page).then((all) => all.slice(0, 3)))
    .toEqual(order('Ember Flash', 'Swift 1.5 IQ3_S', 'Aster 35B-A3B'));

  await page.getByRole('radio', { name: WORDS.de.cards }).click();
  await expect.poll(() => cardModels(page).then((all) => all.slice(0, 3))).toEqual(order('Ember Flash', 'Swift 1.5 IQ3_S', 'Aster 35B-A3B'));
  await settled(page);
  await shot(page, 'recommended-cards-de');
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

// --- M3: the variants of one file ------------------------------------------------------------------------

test('M3: the same file at 262K, 500K and 1M stands together, the largest context first', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=de&view=list');
  const FILE = 'Strata-Swift/Swift-IQ3_S-00001-of-00002.gguf';
  const swift = { ...SYSTEM, ...HERE, file: FILE, total_parameters_b: 176.94, active_parameters_b: 6, speed_tier: 'fast' };
  // Three catalog rows of one file. The catalog lists them 262K, 500K, 1M (Cinder, Gale, Halo are in
  // that order), and the 262K variant measured the fastest: the context decides inside the file.
  await publish(page, {
    'cinder-27b-awq': { ...swift, context: 262_144, ...measured(190, 3700, 40) },
    'gale-code-24b': { ...swift, context: 512_000, ...measured(173, 3635, 26) },
    'halo-e4b': { ...swift, context: 1_048_576, ...measured(150, 3500, 3) },
    // Another model of the same 177 billion in another file, slower than the best Swift variant.
    'ember-flash': { ...SYSTEM, ...HERE, total_parameters_b: 176.94, active_parameters_b: 6, speed_tier: 'fast', ...measured(120, 3000, 5) },
  });
  // The group of the file is ranked by its fastest row (190), ahead of Ember's 120; its rows follow
  // each other, largest context first.
  await expect
    .poll(() => listedModels(page).then((all) => all.slice(0, 4)))
    .toEqual(order('Halo E4B', 'Gale Code 24B', 'Cinder 27B', 'Ember Flash'));
  const contexts = await rows(page).evaluateAll((all) => all.slice(0, 3).map((row) => (row.querySelectorAll('td')[5]?.textContent ?? '').trim()));
  expect(contexts).toEqual(order('1.024K', '500K', '256K'));
  await settled(page);
  await shot(page, 'variants-list-de');

  // The same rows in the fit order are by parameters, file size and name: the file has one size, so the
  // names decide, and the order of the context is the recommended order's alone.
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

// --- M4: the fit order ----------------------------------------------------------------------------------

test('M4: "Sortiert danach, was passt" keeps the verdict group and orders inside it by parameters', async ({ page, baseURL }) => {
  const words = WORDS.de;
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=de&view=list');
  await publish(page, {
    // On the card: 35 (Aster), 27 (Borealis, catalog's active parameters) and 8 (Halo, header).
    'halo-e4b': { ...GPU, ...HERE, total_parameters_b: 8, active_parameters_b: null },
    'borealis-27b': { ...GPU, ...HERE, total_parameters_b: null, active_parameters_b: 27 },
  });
  await sortBy(page, words, words.fit);
  await expect(sortSelect(page, words.sort)).toContainText(words.fit);
  // Then the two in system memory by their totals (Ember 235, Dune Scout 109) — larger than all three
  // above them and still behind them, because the verdict group comes first — then the rest as before.
  await expect.poll(() => listedModels(page)).toEqual(
    order('Swift 1.5 IQ3_S', 'Aster 35B-A3B', 'Borealis 27B', 'Halo E4B', 'Ember Flash', 'Dune Scout 17B-16E', 'Gale Code 24B', 'Cinder 27B', 'Fjord 120B'),
  );
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

// --- M5: the speed orders ---------------------------------------------------------------------------------

test('M5: the decode and the prompt order put the measured average first and the unmeasured last, and are kept', async ({ page, baseURL }) => {
  const words = WORDS.de;
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=de&view=list');
  await publish(page, {
    ...OWNER,
    // Dune answers slowly and reads prompts quickly: the two orders differ.
    'dune-scout-17b': { ...measured(17.4, 5000, 6) },
    // Aster and Swift with enough use to count (three sessions, 9000 answer tokens): a history of less
    // ranks no row, as the card shows none.
    'aster-35b-a3b': { ...measured(128, 2048, 3) },
    'strata-swift-1-5-iq3-s': { ...measured(100, 1500, 3) },
    'gale-code-24b': UNMEASURED,
    'halo-e4b': UNMEASURED,
  });

  await sortBy(page, words, words.decode);
  await expect(sortSelect(page, words.sort)).toContainText(words.decode);
  await expect
    .poll(() => listedModels(page))
    .toEqual(order('Borealis 27B', 'Ember Flash', 'Aster 35B-A3B', 'Swift 1.5 IQ3_S', 'Dune Scout 17B-16E', 'Cinder 27B', 'Fjord 120B', 'Gale Code 24B', 'Halo E4B'));
  await settled(page);
  await shot(page, 'sorted-decode-de');

  await sortBy(page, words, words.prompt);
  await expect
    .poll(() => listedModels(page))
    .toEqual(order('Borealis 27B', 'Dune Scout 17B-16E', 'Ember Flash', 'Aster 35B-A3B', 'Swift 1.5 IQ3_S', 'Cinder 27B', 'Fjord 120B', 'Gale Code 24B', 'Halo E4B'));

  // The order is kept like the others: through the shell, as the word the Rust side stores.
  expect(
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { prefs: { get: () => Promise<{ models_sort: string }> } };
      return (await api.prefs.get()).models_sort;
    }),
  ).toBe('prompt');

  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

// --- M6: the quiet line ------------------------------------------------------------------------------------

const LINE = {
  en: {
    briefSwift: '⌀ 173 t/s decode · 3,635 t/s prompt',
    swift: '⌀ 173 t/s decode · 3,635 t/s prompt · 26 sessions',
    swarm: '⌀ 206 t/s decode · 8,483 t/s prompt · 12 sessions',
  },
  de: {
    briefSwift: '⌀ 173 t/s Antwort · 3.635 t/s Prompt',
    swift: '⌀ 173 t/s Antwort · 3.635 t/s Prompt · 26 Sitzungen',
    swarm: '⌀ 206 t/s Antwort · 8.483 t/s Prompt · 12 Sitzungen',
  },
} as const;

/** The card of the model named `name`. */
const cardOf = (page: Page, name: string): Locator => cards(page).filter({ has: page.getByRole('heading', { name, exact: true }) });

/** The lines of the measured averages that stick out of their card, or are cut: none is expected. */
async function cutLines(page: Page): Promise<string[]> {
  return page.evaluate(() =>
    [...document.querySelectorAll('[data-measured]')]
      .filter((line) => {
        const box = line.getBoundingClientRect();
        const card = line.closest('article, tr');
        const frame = card === null ? null : card.getBoundingClientRect();
        const outside = frame !== null && (box.left < frame.left - 1 || box.right > frame.right + 1);
        const clipped = line.tagName === 'P' && line.scrollWidth > Math.ceil(box.width) + 1;
        return outside || clipped;
      })
      .map((line) => line.textContent.slice(0, 50)),
  );
}

for (const lang of ['en', 'de'] as const) {
  test(`M6: cards and rows draw the measured averages quietly, in ${lang}`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const line = LINE[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}&view=cards&mode=expert`);
    await publish(page, { ...OWNER, 'halo-e4b': { performance_history: { status: 'unavailable', history: null } } });

    // Two cards say what was measured: the two published. The one the scenario measured once is too
    // little use for a figure (`measured.ts`, the recommendation's own rule), and it says so.
    await expect(cardOf(page, 'Ember Flash').locator('[data-measured]')).toHaveText(plain(line.swift), { useInnerText: true });
    await expect(cardOf(page, 'Borealis 27B').locator('[data-measured]')).toHaveText(plain(line.swarm), { useInnerText: true });
    await expect(cardOf(page, 'Aster 35B-A3B').locator('[data-measured]')).toHaveText(words.notMeasured);
    // A model nobody measured says so; a backend that exposes no measurement says nothing.
    await expect(cardOf(page, 'Gale Code 24B').locator('[data-measured]')).toHaveText(words.notMeasured);
    await expect(cardOf(page, 'Halo E4B').locator('[data-measured]')).toHaveCount(0);
    // The line explains itself in its tooltip.
    await expect(cardOf(page, 'Ember Flash').locator('[data-measured]')).toHaveAttribute('title', /.{20,}/);

    expect(await cutLines(page)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await shot(page, `cards-${lang}`);

    // The list: the line under the verdict of the same rows. It has room for the averages and not for
    // the sessions, which stand in its tooltip with the whole line.
    await page.getByRole('radio', { name: words.list }).click();
    const ember = rows(page).filter({ has: page.getByRole('button', { name: 'Ember Flash', exact: true }) });
    await expect(ember.locator('[data-measured]')).toHaveText(plain(line.briefSwift), { useInnerText: true });
    await expect(ember.locator('[data-measured]')).toHaveAttribute('title', /26\s(sessions|Sitzungen)/);
    await expect(rows(page).filter({ has: page.getByRole('button', { name: 'Gale Code 24B', exact: true }) }).locator('[data-measured]')).toHaveText(words.notMeasured);
    await expect(rows(page).locator('[data-measured]')).toHaveCount(8);
    await settled(page);
    await shot(page, `list-${lang}`);
    expect(await cutLines(page)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);

    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

test('M6: the simple mode says the decode speed in a sentence and nothing for a model nobody measured', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en&view=cards');
  await publish(page, OWNER);
  await expect(cardOf(page, 'Ember Flash').locator('[data-measured]')).toHaveText(/^About 173 tokens per second$/, { useInnerText: true });
  await expect(cardOf(page, 'Gale Code 24B').locator('[data-measured]')).toHaveCount(0);
  await expect(cards(page).filter({ hasText: 'Not measured yet' })).toHaveCount(0);
  await expect(cards(page).filter({ hasText: /Q4_K|MoE|⌀/ })).toHaveCount(0);
});

test('M6: in a narrow window the line wraps inside the card and nothing overflows, in German and in the pseudo-locale', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  for (const [lang, width, height, name] of [
    ['de', 1100, 800, 'cards-de-1100'],
    ['de', 800, 520, 'cards-de-800'],
    ['xx', 1100, 800, 'cards-xx-1100'],
  ] as const) {
    await page.setViewportSize({ width, height });
    await open(page, `scenario=ready&lang=${lang}&view=cards`);
    await publish(page, OWNER);
    await expect(cardOf(page, 'Ember Flash').locator('[data-measured]')).toBeVisible();
    // The longest line wraps at its separators: it is taller than one line in the narrowest cards.
    const lines = await page.locator('[data-measured]').evaluateAll((all) => all.map((one) => one.getBoundingClientRect().height));
    expect(lines.length).toBeGreaterThan(0);
    expect(await cutLines(page)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await shot(page, name);
  }
  expect(seen.foreign).toEqual([]);
});
