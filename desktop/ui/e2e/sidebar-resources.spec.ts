import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, playScenario, ready, seriousViolations, settled } from './helpers.ts';

// The sidebar's resource meter: the card and the machine, each in one bar of the model's part and
// the other programs' part, above the live-model card. Normal, tight (the mockup's 92 %), no-GPU and
// the rail's compact form are asserted here; the pictures go to `target/agent/shots/` (Task FT1).

/** Where the task's review shots go. `target/` is ignored by git. */
const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

function shot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `${name}.png`);
}

type Lang = 'en' | 'de';

/** Opens the start page of `scenario` at `size`, in the dark theme. */
async function open(page: Page, scenario: string, lang: Lang = 'en', size = { width: 1280, height: 860 }): Promise<void> {
  await page.setViewportSize(size);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=${scenario}&theme=dark&lang=${lang}#/`);
  await ready(page);
  await settled(page);
}

const sidebar = (page: Page): Locator => page.getByRole('complementary');
const meter = (page: Page): Locator => sidebar(page).getByRole('link', { name: /^(Memory|Speicher):/ });
/** One pool of the meter: the card (`GPU`) and the machine (`RAM`), as the component names them. */
const pool = (page: Page, which: 'GPU' | 'RAM'): Locator => meter(page).locator(`[data-meter-pool="${which}"]`);

/**
 * Other programs fill both pools beside a small model: 31 744 MiB of the 32 768 MiB card in use, the
 * model’s process holding 512 of it, and the machine's memory in use to its last MiB. That leaves
 * no room for a model, which is what the meter calls tight; the model’s own part never is.
 */
async function crowd(page: Page): Promise<void> {
  await page.evaluate(() => {
    const fixture = Reflect.get(window, 'ibFixture') as {
      dashboard(): Promise<{ gpu: Record<string, unknown>; host: Record<string, unknown> | null; sampled_at_ms: number }>;
      push(event: unknown): void;
    };
    void fixture.dashboard().then((dashboard) => {
      Object.assign(dashboard.gpu, { memory_used_mib: 31_744, memory_free_mib: 1_024, model_memory_mib: 512 });
      dashboard.host = { ...(dashboard.host ?? {}), memory_total_mib: 94_208, memory_used_mib: 94_208 };
      dashboard.sampled_at_ms = Date.now();
      fixture.push({ kind: 'dashboard', dashboard });
    });
  });
}

test.describe('the meter of the sidebar', () => {
  test('names both pools, the numbers and the hardware, in English', async ({ page }) => {
    await open(page, 'ready');
    const block = meter(page);

    await expect(block).toBeVisible();
    await expect(pool(page, 'GPU')).toContainText('GPU memory');
    await expect(pool(page, 'RAM')).toContainText('System memory');
    // The scenario's board: 17 408 MiB of 32 768, the model's process 16 384; the machine: 58 470 of 94 208.
    await expect(pool(page, 'GPU')).toContainText('17.0 / 32.0 GB');
    await expect(pool(page, 'RAM')).toContainText('57.1 / 93.6 GB');
    await expect(block.getByText('Model', { exact: true })).toBeVisible();
    await expect(block.getByText('Other apps', { exact: true })).toBeVisible();
    await expect(block.locator('[data-hardware-line]')).toBeVisible();
    await expect(block.locator('[data-hardware-line]')).toHaveAttribute('title', 'NVIDIA GeForce RTX 5090\nAMD Ryzen 7 9800X3D · 16 threads');
    // The processor has a line of its own under the card, with its threads (rc15).
    await expect(block.locator('[data-hardware-cpu]')).toHaveText(/^AMD Ryzen 7 9800X3D\s*16 threads$/);
    await expect(block.locator('[role="img"]')).toHaveCount(2);
    await expect(block.locator('[role="img"] i.bg-mem-weights')).toHaveCount(2);
    await expect(block.locator('[role="img"] i.bg-mem-other')).toHaveCount(2);
    // Nothing is lent: no third part in either bar, no word for it in the legend (SB1).
    await expect(block.locator('[data-meter-loan]')).toHaveCount(0);
    await expect(block.locator('[role="img"] i.bg-mem-engine')).toHaveCount(0);
    await expect(block.getByText('Lent', { exact: true })).toHaveCount(0);
    // Each bar tells its numbers, and the whole block says them in one sentence.
    await expect(pool(page, 'GPU').locator('[role="img"]')).toHaveAccessibleName(
      'GPU memory: 17.0 of 32.0 GB in use, the model holds 16.0',
    );
    // The block's name is the whole reading: the summary sentence first, then what it holds.
    await expect(block).toHaveAccessibleName(/^Memory: GPU 17\.0 of 32\.0 GB; system memory 57\.1 of 93.6 GB/);
    await expect(block.getByText(/^Tight:/)).toBeHidden();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('ft1-meter-normal-dark-en') });
  });

  test('says the same words in German', async ({ page }) => {
    await open(page, 'ready', 'de');
    const block = meter(page);

    await expect(pool(page, 'GPU')).toContainText('Grafikspeicher');
    await expect(pool(page, 'RAM')).toContainText('Arbeitsspeicher');
    await expect(pool(page, 'GPU')).toContainText('17,0 / 32,0 GB');
    await expect(pool(page, 'RAM')).toContainText('57,1 / 93,6 GB');
    await expect(block.locator('[data-hardware-line]')).toBeVisible();
    await expect(block.locator('[data-hardware-line]')).toHaveAttribute('title', 'NVIDIA GeForce RTX 5090\nAMD Ryzen 7 9800X3D · 16 Threads');
    await expect(block).toHaveAccessibleName(/^Speicher: GPU 17,0 von 32,0 GB; Arbeitsspeicher 57,1 von 93,6 GB/);
    await page.screenshot({ path: shot('ft1-meter-normal-dark-de') });
  });

  test('is not tight while the model that runs fills the card itself', async ({ page }) => {
    // The `strata` scenario runs a pack that fills the card on purpose: 30 720 MiB of 32 768, 29 696
    // of them the engine's. The installed app called that tight; it is the model working as planned.
    await open(page, 'strata');
    await expect(pool(page, 'GPU')).toContainText('30.0 / 32.0 GB');
    await expect(meter(page).locator('svg.lucide-triangle-alert')).toHaveCount(0);
    await expect(meter(page)).not.toContainText('Tight');
  });

  test('is tight, in the warn colour, with the words and the triangle', async ({ page }) => {
    await open(page, 'ready');
    await crowd(page);
    const block = meter(page);

    await expect(pool(page, 'GPU')).toContainText('Tight: only 1.0 GB free');
    await expect(pool(page, 'RAM')).toContainText('Tight: only 0.0 GB free');
    // One triangle per pool, in the line that names what is left.
    await expect(pool(page, 'GPU').locator('svg.lucide-triangle-alert')).toHaveCount(1);
    await expect(block.locator('svg.lucide-triangle-alert')).toHaveCount(2);
    // The number of a tight pool is the warn foreground; the bar itself is drawn as it always is.
    await expect(pool(page, 'GPU').locator('b.text-warn-fg')).toHaveCount(1);
    await expect(pool(page, 'RAM').locator('b.text-warn-fg')).toHaveCount(1);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('ft1-meter-tight-dark-en') });
  });

  test('says so in German, and keeps the legend and the hardware line', async ({ page }) => {
    await open(page, 'ready', 'de');
    await crowd(page);
    const block = meter(page);

    await expect(pool(page, 'GPU')).toContainText('Knapp: nur noch 1,0 GB frei');
    await expect(block.getByText('Modell', { exact: true })).toBeVisible();
    await expect(block.locator('[data-hardware-line]')).toBeVisible();
    await expect(block.locator('[data-hardware-line]')).toHaveAttribute('title', 'NVIDIA GeForce RTX 5090\nAMD Ryzen 7 9800X3D · 16 Threads');
    await page.screenshot({ path: shot('ft1-meter-tight-dark-de') });
  });

  test('shows a dash for a card the daemon cannot read, and keeps the machine', async ({ page }) => {
    await open(page, 'ready');
    // The daemon's own shape of an unreadable board: `available: false` with a reason, no memory.
    await page.evaluate(() => {
      const fixture = Reflect.get(window, 'ibFixture') as {
        dashboard(): Promise<Record<string, unknown>>;
        push(event: unknown): void;
      };
      void fixture.dashboard().then((dashboard) => {
        dashboard.gpu = { available: false, error: 'the card of this PC cannot be read' };
        dashboard.sampled_at_ms = Date.now();
        fixture.push({ kind: 'dashboard', dashboard });
      });
    });

    const block = meter(page);
    await expect(block.locator('[data-hardware-line]')).toHaveAttribute('title', 'GPU not readable\nAMD Ryzen 7 9800X3D · 16 threads');
    await expect(pool(page, 'GPU').locator('[data-meter-value="none"]')).toHaveText('–');
    // The empty track stays empty; the machine's pool keeps its numbers.
    await expect(pool(page, 'GPU').locator('[role="img"] i')).toHaveCount(0);
    await expect(pool(page, 'RAM')).toContainText('57.1 / 93.6 GB');
    await expect(block).toHaveAccessibleName(/^Memory: GPU not readable; system memory 57\.1 of 93.6 GB/);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('ft1-meter-nogpu-dark-en') });
  });

  test('is the compact form in the rail, with the numbers in its tooltip', async ({ page }) => {
    await open(page, 'ready', 'en', { width: 800, height: 520 });
    const block = meter(page);

    expect((await block.boundingBox())?.width).toBeCloseTo(40, 0);
    // The rail shows the short name over a 28 px bar; the numbers and the hardware line are gone.
    await expect(pool(page, 'GPU').getByText('GPU', { exact: true })).toBeVisible();
    await expect(pool(page, 'GPU').getByText('GPU memory', { exact: true })).toBeHidden();
    await expect(block.getByText('17.0 / 32.0 GB')).toBeHidden();
    await expect(block.locator('[data-hardware-line]')).toBeHidden();
    expect(((await block.locator('[role="img"]').first().boundingBox())?.width ?? 0)).toBeCloseTo(28, 0);

    await block.hover();
    const tip = page.getByRole('tooltip');
    await expect(tip).toBeVisible();
    await expect(tip).toContainText('GPU memory');
    await expect(tip).toContainText('System memory');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('ft1-meter-rail-dark-en') });
  });

  test('follows the daemon at the cadence of the start page', async ({ page }) => {
    await open(page, 'ready');
    await expect(pool(page, 'GPU')).toContainText('17.0 / 32.0 GB');

    // The one sample the store keeps moves the meter, as it moves the start page's card.
    await playScenario(page, 'strata');
    await expect(pool(page, 'GPU')).toContainText('30.0 / 32.0 GB');
    await expect(pool(page, 'GPU')).not.toContainText('Tight');
  });

  test('is clean for axe, in both languages, at the sizes of the review', async ({ page }) => {
    for (const lang of ['en', 'de'] as const) {
      for (const size of [{ width: 1280, height: 860 }, { width: 1100, height: 700 }, { width: 2000, height: 1100 }]) {
        await open(page, 'ready', lang, size);
        await expect(meter(page)).toBeVisible();
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
      }
    }
  });

  test('keeps its bars, numbers and verdict in a window under 760 px high', async ({ page }) => {
    await open(page, 'ready', 'en', { width: 1280, height: 700 });
    const block = meter(page);

    await expect(pool(page, 'GPU')).toContainText('17.0 / 32.0 GB');
    await expect(block.locator('[role="img"]')).toHaveCount(2);
    // The legend and the hardware line are what a short window drops.
    await expect(block.getByText('Other apps', { exact: true })).toBeHidden();
    await expect(block.locator('[data-hardware-line]')).toBeHidden();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('ft1-meter-short-dark-en') });
  });

  test('is a link to the start page, like the model status', async ({ page }) => {
    await open(page, 'ready', 'en');
    await page.goto('/?scenario=ready&theme=dark&lang=en#/models');
    await ready(page);

    await meter(page).click();
    expect(await page.evaluate(() => window.location.hash)).toBe('#/');
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  });

  test('the review pictures: the rail in German, the unreadable card in German, and the memory card of the start page', async ({ page }) => {
    // The rail is what a window under 960 px draws, so its picture is taken in a window that narrow.
    await open(page, 'ready', 'de', { width: 940, height: 860 });
    await expect(meter(page)).toBeVisible();
    await page.screenshot({ path: shot('ft1-meter-rail-dark-de') });

    await open(page, 'ready', 'de');
    await page.evaluate(() => {
      const fixture = Reflect.get(window, 'ibFixture') as {
        dashboard(): Promise<Record<string, unknown>>;
        push(event: unknown): void;
      };
      void fixture.dashboard().then((dashboard) => {
        dashboard.gpu = { available: false, error: 'die GPU dieses PCs ließ sich nicht auslesen' };
        dashboard.sampled_at_ms = Date.now();
        fixture.push({ kind: 'dashboard', dashboard });
      });
    });
    await expect(meter(page).locator('[data-hardware-line]')).toHaveAttribute('title', 'GPU nicht lesbar\nAMD Ryzen 7 9800X3D · 16 Threads');
    await page.screenshot({ path: shot('ft1-meter-nogpu-dark-de') });

    // The card the meter links to, in the same window, from the same numbers.
    await open(page, 'ready', 'en');
    await expect(page.locator('#main').getByRole('heading', { level: 2, name: 'Memory' })).toBeVisible();
    await page.screenshot({ path: shot('ft1-home-memory-dark-en') });
    await open(page, 'strata', 'de');
    await expect(page.locator('#main').getByRole('heading', { level: 2, name: 'Speicher' })).toBeVisible();
    await page.screenshot({ path: shot('ft1-home-memory-tight-dark-de') });
  });
});

// SB1: while the card is lent (a GPU lease) the bar has a part of its own for the borrower's
// memory, in the colour the start page's memory card gives the loan, with a word in the legend and
// the holder in the tooltip and in the sentences for assistive technology.
test.describe('the meter of a lent card (SB1)', () => {
  /** The width of the box of `locator`, in px. */
  async function widthOf(locator: Locator): Promise<number> {
    const box = await locator.boundingBox();
    if (box === null) throw new Error('the box is not drawn');
    return box.width;
  }

  test('books the lease holder’s memory as the loan, in English', async ({ page }) => {
    // The `lease` board: 9 216 MiB of 32 768 in use, no model; the holder's process holds 8 192 of
    // it, the desktop's own 1 024 are the other apps'.
    await open(page, 'lease');
    const block = meter(page);
    const gpu = pool(page, 'GPU');

    await expect(gpu).toContainText('9.0 / 32.0 GB');
    await expect(gpu.locator('[data-meter-loan]')).toHaveCount(1);
    await expect(gpu.locator('[role="img"] i.bg-mem-engine')).toHaveCount(1);
    // The machine's memory is never lent.
    await expect(pool(page, 'RAM').locator('[data-meter-loan]')).toHaveCount(0);
    // A quarter of the card's size is a quarter of the bar.
    const bar = await widthOf(gpu.locator('[role="img"]'));
    expect(Math.abs((await widthOf(gpu.locator('[data-meter-loan]'))) - bar / 4)).toBeLessThan(1);
    // The legend names it in one word; the other two words stay.
    await expect(block.getByText('Lent', { exact: true })).toBeVisible();
    await expect(block.getByText('Model', { exact: true })).toBeVisible();
    await expect(block.getByText('Other apps', { exact: true })).toBeVisible();
    await expect(gpu.locator('[role="img"]')).toHaveAccessibleName(
      'GPU memory: 9.0 of 32.0 GB in use, the model holds 0.0, 8.0 GB lent to render-job',
    );
    await expect(block).toHaveAccessibleName(/^Memory: GPU 9\.0 of 32\.0 GB, 8\.0 GB lent to render-job; system memory 55\.1 of 92\.0 GB/);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('sb1-meter-lease-dark-en') });

    // The tooltip names the holder, in the words of the start page's memory card.
    await block.hover();
    const tip = page.getByRole('tooltip');
    await expect(tip).toBeVisible();
    await expect(tip).toContainText('render-job (loan)');
    await expect(tip.getByText('render-job (loan)').locator('..')).toContainText('8.0');
    await expect(tip.getByText('Other apps').first().locator('..')).toContainText('1.0');
    await page.screenshot({ path: shot('sb1-meter-lease-tooltip-dark-en') });
  });

  test('says the same in German, with two marked processes of one holder as one loan', async ({ page }) => {
    // The `borrower` board: 27 978 MiB in use; an engine (21 268) and a speech process (5 686) carry
    // the holder's mark, 1 024 belong to the desktop and to nobody.
    await open(page, 'borrower', 'de');
    const block = meter(page);
    const gpu = pool(page, 'GPU');

    await expect(gpu).toContainText('27,3 / 32,0 GB');
    await expect(gpu.locator('[data-meter-loan]')).toHaveCount(1);
    await expect(block.getByText('Verliehen', { exact: true })).toBeVisible();
    await expect(block.getByText('Andere Apps', { exact: true })).toBeVisible();
    await expect(gpu.locator('[role="img"]')).toHaveAccessibleName(
      'Grafikspeicher: 27,3 von 32,0 GB belegt, das Modell hält 0,0, 26,3 GB verliehen an voice-agent',
    );
    await expect(block).toHaveAccessibleName(/^Speicher: GPU 27,3 von 32,0 GB, 26,3 GB verliehen an voice-agent; Arbeitsspeicher/);
    await page.screenshot({ path: shot('sb1-meter-borrower-dark-de') });

    await block.hover();
    const tip = page.getByRole('tooltip');
    await expect(tip).toContainText('voice-agent (Ausleihe)');
    await expect(tip.getByText('voice-agent (Ausleihe)').locator('..')).toContainText('26,3');
    await page.screenshot({ path: shot('sb1-meter-borrower-tooltip-dark-de') });
  });

  test('draws the loan in the colour of the start page’s memory card, and the same size', async ({ page }) => {
    await open(page, 'borrower');
    const loan = pool(page, 'GPU').locator('[data-meter-loan]');
    const home = page.locator('#main').getByRole('img', { name: /GPU memory/ }).locator('i.bg-mem-engine');
    await expect(home).toHaveCount(1);

    const colour = (element: Locator): Promise<string> => element.evaluate((node) => getComputedStyle(node).backgroundColor);
    expect(await colour(loan)).toBe(await colour(home));
    // The same share of the same card: the bars differ in length only by their own track.
    const meterBar = await widthOf(pool(page, 'GPU').locator('[role="img"]'));
    const homeBar = await widthOf(page.locator('#main').getByRole('img', { name: /GPU memory/ }));
    const share = (await widthOf(loan)) / meterBar;
    expect(Math.abs(share - (await widthOf(home)) / homeBar)).toBeLessThan(0.01);
    // The start page's legend and the tooltip name the same holder.
    await expect(page.locator('#main')).toContainText('voice-agent (loan)');
  });

  test('keeps the loan in the rail, in a bar that stays 28 px, and names the holder in its tooltip', async ({ page }) => {
    await open(page, 'borrower', 'en', { width: 940, height: 860 });
    const block = meter(page);

    expect((await block.boundingBox())?.width).toBeCloseTo(40, 0);
    const gpu = pool(page, 'GPU');
    await expect(gpu.locator('[data-meter-loan]')).toHaveCount(1);
    expect(await widthOf(gpu.locator('[role="img"]'))).toBeCloseTo(28, 0);
    expect(await widthOf(gpu.locator('[data-meter-loan]'))).toBeGreaterThan(20);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('sb1-meter-rail-dark-en') });

    await block.hover();
    const tip = page.getByRole('tooltip');
    await expect(tip).toBeVisible();
    await expect(tip).toContainText('voice-agent (loan)');
    // The rail has no legend of its own: the tooltip carries it, with the loan's word.
    await expect(tip.getByText('Lent', { exact: true })).toBeVisible();
  });

  test('keeps the loan in a window under 760 px high, where the legend goes to the tooltip', async ({ page }) => {
    await open(page, 'lease', 'de', { width: 1280, height: 700 });
    const block = meter(page);

    await expect(pool(page, 'GPU').locator('[data-meter-loan]')).toHaveCount(1);
    await expect(block.getByText('Verliehen', { exact: true })).toBeHidden();
    await expect(block.locator('[data-hardware-line]')).toBeHidden();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('sb1-meter-short-dark-de') });

    await block.hover();
    await expect(page.getByRole('tooltip')).toContainText('render-job (Ausleihe)');
  });

  test('follows the lease: the loan appears when the card is lent and is gone when it is back', async ({ page }) => {
    await open(page, 'ready');
    const gpu = pool(page, 'GPU');
    await expect(gpu.locator('[data-meter-loan]')).toHaveCount(0);

    await playScenario(page, 'lease');
    await expect(gpu.locator('[data-meter-loan]')).toHaveCount(1);
    await expect(meter(page).getByText('Lent', { exact: true })).toBeVisible();

    await playScenario(page, 'ready');
    await expect(gpu.locator('[data-meter-loan]')).toHaveCount(0);
    await expect(meter(page).getByText('Lent', { exact: true })).toHaveCount(0);
    await expect(gpu).toContainText('17.0 / 32.0 GB');
  });

  test('is clean for axe with a lent card, in both languages and in the rail', async ({ page }) => {
    for (const lang of ['en', 'de'] as const) {
      for (const scenario of ['lease', 'borrower']) {
        for (const size of [{ width: 1280, height: 860 }, { width: 940, height: 860 }]) {
          await open(page, scenario, lang, size);
          await expect(meter(page)).toBeVisible();
          expect(await overflow(page)).toBeLessThanOrEqual(0);
          expect(await seriousViolations(page)).toEqual([]);
        }
      }
    }
  });
});
