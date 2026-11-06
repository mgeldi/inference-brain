import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// Task AA4 (owner, 2026-11-05): "how much lies on the SSD?" The memory card's disk row used to be a
// subtraction — the file's size, less the card, less system memory — shown only when it came out
// positive, which for a Strata pack whose tables the engine maps never did. The daemon now measures
// it at the backend's own memory map (`model_mapped_mib`, `model_disk_only_mib`), and the row states
// which of the two it is showing:
//
//   1  A fixture board that answers the measured figures draws "Auf der Platte, bei Bedarf gelesen",
//      the figure and the mapped size it stands against, and no trace of the older row.
//   2  Its tooltip says the source in one sentence.
//   3  A board that answers `null` for both keys keeps the arithmetic row with its own words, and a
//      model standing whole on the card draws no disk row at all.
//   4  The row's words fit the card at the shipped width, in German and in the long pseudo-locale.
//
// Fixture mode, headless Chromium, `IB_E2E_PORT=28772`. Nothing here opens a window, reaches the
// daemon, port 8081 or the control socket. The review shots go to `target/agent/shots/aa4-*.png`.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

function shot(name: string): string {
  return resolve(SHOTS, `${name}.png`);
}

const WIDE = { width: 1280, height: 860 };

/** Opens a fixture page in dark German at `size` and waits until it has drawn. */
async function open(page: Page, query: string, size = WIDE): Promise<void> {
  await page.setViewportSize(size);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=${query}&lang=de&theme=dark#/`);
  await ready(page);
  await settled(page);
}

/** The memory card, by the name of its header. */
const memoryCard = (page: Page): Locator => page.getByRole('region', { name: 'Speicher' });

/** The words of `root` that are cut by their own box (a clipped line a screenshot would show). */
function clipped(root: Locator): Promise<string[]> {
  return root.evaluate((element) => {
    const cut: string[] = [];
    for (const node of element.querySelectorAll('span, p, b')) {
      const text = node as HTMLElement;
      const words = text.textContent.trim();
      if (words === '') continue;
      if (text.scrollWidth > text.clientWidth + 1) cut.push(words.slice(0, 40));
    }
    return cut;
  });
}

test.describe('the measured disk row of the memory card', () => {
  test('a board that answers the mapping figures draws the measured row, in German, at 1280', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'strata');
    const card = memoryCard(page);
    await expect(card).toBeVisible();
    await expect(card.getByText('Auf der Platte, bei Bedarf gelesen', { exact: true })).toBeVisible();
    // 46 GiB of the pack mapped, 12.4 GiB of it not in RAM: the row is that figure, and the caption
    // states the mapped size — not "of a 85 GB file", which is the arithmetic's caption.
    await expect(card.getByText('von 46,0 GB gemappt')).toBeVisible();
    await expect(card.getByText('12,4', { exact: true })).toBeVisible();
    await expect(
      card.getByRole('img', { name: '12,4 von 46,0 GB gemappt stehen auf der Platte und werden bei Bedarf gelesen' }),
    ).toBeVisible();
    // The older row is gone, in label, caption and spoken summary alike.
    await expect(card.getByText('Auf der Platte, gestreamt')).toHaveCount(0);
    await expect(card.getByText(/GB-Datei/)).toHaveCount(0);
    await expect(card.getByText(/gestreamt/)).toHaveCount(0);

    // The card is a read: nothing on it sends the daemon a command (the fixture records what it sends).
    expect((await calls(page)).filter((call) => call.startsWith('dispatch'))).toEqual([]);
    // The disk rail is one of the card's bars, each drawn as an image with its own spoken numbers.
    expect(await card.getByRole('img').count()).toBeGreaterThanOrEqual(3);
    // The bar is drawn on the scale all three bars share (the 92 GB of the machine): the offload
    // segment is 12.4 of that, 13.5 % of the rail's width, and its line lies inside the card.
    const bar = card.getByRole('img', { name: /gemappt/ });
    const barBox = await bar.boundingBox();
    const cardBox = await card.boundingBox();
    expect(barBox, 'the disk bar is drawn').not.toBeNull();
    expect(cardBox, 'the card is drawn').not.toBeNull();
    const inside =
      barBox !== null &&
      cardBox !== null &&
      barBox.x >= cardBox.x - 1 &&
      barBox.y >= cardBox.y - 1 &&
      barBox.x + barBox.width <= cardBox.x + cardBox.width + 1 &&
      barBox.y + barBox.height <= cardBox.y + cardBox.height + 1;
    expect(inside, 'the disk bar lies in the card').toBe(true);
    const drawn = await bar.evaluate((element) => {
      const segment = element.querySelector('i');
      const own = segment?.getBoundingClientRect();
      const rail = element.getBoundingClientRect();
      return own && rail.width > 0 ? own.width / rail.width : null;
    });
    expect(drawn, 'the segment is drawn').not.toBeNull();
    // The disk bar's own scale is the mapped size (rc13: every bar on its own scale): 12.4 of 46 GiB.
    expect(Math.abs((drawn ?? 0) - 12_698 / 47_104) < 0.01, `the segment is ${(100 * (drawn ?? 0)).toFixed(1)} % of the rail`).toBe(true);
    expect(await clipped(card)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await page.screenshot({ path: shot('aa4-home-strata-dark-de') });
  });

  test('the tooltip of the measured row says its source in one sentence', async ({ page }) => {
    await open(page, 'strata');
    const card = memoryCard(page);
    await card.getByRole('button', { name: 'Auf der Platte, bei Bedarf gelesen' }).click();
    const bubble = page.getByRole('dialog');
    await expect(bubble).toBeVisible();
    const words = (await bubble.innerText()).trim();
    // One sentence, naming where the number comes from. No "Sie", no instruction: the card states a
    // fact of the machine.
    expect(words.startsWith('Am Speicherplan des Backends gemessen:')).toBe(true);
    expect((words.match(/[.!?]/g) ?? []).length).toBe(1);
    expect(words).toContain('bei Bedarf von der Platte gelesen');
    // The bubble is a 260 px card: fully on the screen, above the row it explains.
    const box = await bubble.boundingBox();
    expect(box).not.toBeNull();
    const viewport = page.viewportSize();
    expect(box !== null && box.x >= 0 && box.x + box.width <= (viewport?.width ?? 0)).toBe(true);
    expect(box !== null && box.y >= 0 && box.y + box.height <= (viewport?.height ?? 0)).toBe(true);
    await page.screenshot({ path: shot('aa4-home-strata-tooltip-dark-de') });
  });

  test('a board that answers no mapping keeps the arithmetic row, with the file as its caption', async ({ page }) => {
    await open(page, 'ready');
    const card = memoryCard(page);
    // The `ready` fixture's daemon measured nothing (both keys are `null`), so the row is the file
    // less the card less system memory, and it says so with its own words.
    await expect(card.getByText('Auf der Platte, gestreamt', { exact: true })).toBeVisible();
    await expect(card.getByText(/von einer .*-GB-Datei/)).toBeVisible();
    // The measured row's words stand nowhere: the daemon's `null` is answered by the older figures,
    // not by a mix of the two.
    await expect(card.getByText('Auf der Platte, bei Bedarf gelesen')).toHaveCount(0);
    await expect(card.getByText(/gemappt/)).toHaveCount(0);
    expect(await clipped(card)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa4-home-ready-dark-de') });
  });

  test('a model standing whole on the card draws no disk row, measured or computed', async ({ page }) => {
    await open(page, 'resident');
    const card = memoryCard(page);
    await expect(card.getByText('Arbeitsspeicher')).toBeVisible();
    await expect(card.getByText('Auf der Platte, bei Bedarf gelesen')).toHaveCount(0);
    await expect(card.getByText('Auf der Platte, gestreamt')).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('aa4-home-resident-dark-de') });
  });

  test('a measured zero says that nothing of the model lies on the disk', async ({ page }) => {
    // The daemon read the backend's memory map and found none of the model's files mapped (Strata
    // reads its pack into the card and system memory): the card answers "nothing on the disk".
    await open(page, 'resident');
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as {
        dashboard: () => Promise<{ gpu: Record<string, unknown> | null }>;
        push: (event: unknown) => void;
      };
      const dashboard = await api.dashboard();
      api.push({ kind: 'dashboard', dashboard: { ...dashboard, gpu: { ...dashboard.gpu, model_mapped_mib: 0, model_disk_only_mib: 0 } } });
    });
    const card = memoryCard(page);
    await expect(card.locator('[data-disk-none]')).toContainText('Auf der Platte');
    await expect(card.locator('[data-disk-none]')).toContainText('nichts – alles liegt in GPU und Arbeitsspeicher');
    await expect(card.getByText('Auf der Platte, bei Bedarf gelesen')).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });

  test('the longer words of the pseudo-locale do not cut the row at the shipped width', async ({ page }) => {
    await page.setViewportSize(WIDE);
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=strata&lang=xx&theme=dark#/');
    await ready(page);
    await settled(page);
    // The card, by its header's id: in the pseudo-locale its name is not the German word.
    const card = page.locator('[aria-labelledby="home-memory"]');
    // The measured row is drawn with the longest label the catalogs hold; nothing may hang out of
    // the card: every line of it, in the locale that grows every string by 40 %.
    await expect(card).toBeVisible();
    expect(await card.locator('span').count()).toBeGreaterThan(4);
    expect(await clipped(card)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
  });
});
