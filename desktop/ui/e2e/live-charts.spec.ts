import { expect, test, type Page } from '@playwright/test';

import { ready } from './helpers.ts';

// The answer-speed chart moves by itself, the same on the start page and in Activity: its window
// follows the clock between two polls, a running answer stands at its right edge, a window that is
// hidden draws nothing, and a person who wants no motion gets still pictures. Read from what the
// canvas is asked to draw (counted calls), never from pixels.

/** Counts the canvas' clears, one per drawing. */
async function counting(page: Page): Promise<void> {
  await page.addInitScript(() => {
    Reflect.set(window, '__draws', 0);
    const prototype = CanvasRenderingContext2D.prototype;
    // eslint-disable-next-line @typescript-eslint/unbound-method -- why: it is called with its own `this` below.
    const original = prototype.clearRect;
    prototype.clearRect = function counted(this: CanvasRenderingContext2D, ...rect: [number, number, number, number]) {
      Reflect.set(window, '__draws', (Reflect.get(window, '__draws') as number) + 1);
      original.apply(this, rect);
    };
  });
}

/** How often the page drew in `ms`. */
async function drawsIn(page: Page, ms: number): Promise<number> {
  const read = (): Promise<number> => page.evaluate(() => Reflect.get(window, '__draws') as number);
  const before = await read();
  await page.waitForTimeout(ms);
  return (await read()) - before;
}

/** Pushes a dashboard on which an answer is written at `tps`, or none; `finished` adds one that ended just now. */
async function answering(page: Page, tps: number | null, phase = tps === null ? 'idle' : 'decode', finished = false): Promise<void> {
  await page.evaluate(async ({ speed, step, done }) => {
    const fixture = Reflect.get(window, 'ibFixture') as { dashboard: () => Promise<Record<string, unknown>>; push: (event: unknown) => void };
    const next = structuredClone(await fixture.dashboard()) as { sampled_at_ms: number; telemetry: { stale: boolean; current: Record<string, unknown>; recent_requests: Record<string, unknown>[] } };
    next.sampled_at_ms = Date.now() + 1000;
    next.telemetry.stale = false;
    next.telemetry.current = { ...next.telemetry.current, phase: step, decode_tps: speed, processing_requests: speed === null ? 0 : 1 };
    if (done) next.telemetry.recent_requests = [{ ...next.telemetry.recent_requests[0], ended_ms: Date.now() }, ...next.telemetry.recent_requests];
    fixture.push({ kind: 'dashboard', dashboard: next });
  }, { speed: tps, step: phase, done: finished });
}

for (const [name, route] of [
  ['the start page', '/'],
  ['Activity', '/activity'],
] as const) {
  test.describe(`${name}: the speed chart is live`, () => {
    const open = async (page: Page, motion: 'no-preference' | 'reduce' = 'no-preference'): Promise<void> => {
      await counting(page);
      await page.emulateMedia({ reducedMotion: motion });
      await page.goto(`/?scenario=ready&lang=en&theme=dark#${route}`);
      await ready(page);
      await expect(page.locator('[data-chart-id="speed"]')).toBeVisible();
      await page.waitForTimeout(1500);
    };

    test('it moves on between two polls, a few small steps a second', async ({ page }) => {
      await open(page);
      const draws = await drawsIn(page, 2000);
      expect(draws).toBeGreaterThan(1);
      // two charts, a blend at most: far from sixty a second each
      expect(draws).toBeLessThan(120);
    });

    test('a running answer stands at the edge with its speed, and leaves when it is done', async ({ page }) => {
      await open(page);
      await answering(page, null, 'prefill');
      await expect(page.getByText('Reading the prompt')).toBeVisible();
      await answering(page, 91.5);
      await expect(page.getByText('Reading the prompt')).toHaveCount(0);
      const now = page.locator('[data-running-speed]');
      await expect(now).toContainText('91.5');
      await expect(page.locator('[data-chart-id="speed"][data-running]')).toHaveCount(1);
      await answering(page, 120);
      await expect(now).toContainText('120');
      await answering(page, null);
      await expect(now).toHaveCount(0);
      await expect(page.locator('[data-chart-id="speed"][data-running]')).toHaveCount(0);
    });

    test('the running answer stays in the picture when it is faster than all before and another one ends', async ({ page }) => {
      await open(page);
      await answering(page, 900, 'decode', true);
      const chart = page.locator('[data-chart-id="speed"]');
      const seen = await chart.evaluate(async (element) => {
        const end = element.querySelector<HTMLElement>('.ib-chart-end');
        const out: string[] = [];
        for (let turn = 0; turn < 12; turn += 1) {
          await new Promise((resolve) => setTimeout(resolve, 100));
          const y = Number(/, (-?[\d.]+)px/.exec(end?.style.transform ?? '')?.[1] ?? Number.NaN);
          if (end?.hidden !== false || !(y >= 0)) out.push(`${String(turn)}: hidden ${String(end?.hidden)}, y ${String(y)}`);
        }
        return out;
      });
      expect(seen).toEqual([]);
    });

    test('a hidden window draws nothing, and goes on when it is back', async ({ page }) => {
      await open(page);
      await page.evaluate(() => { document.documentElement.setAttribute('data-window', 'hidden'); });
      await page.waitForTimeout(100);
      expect(await drawsIn(page, 1500)).toBe(0);
      await page.evaluate(() => { document.documentElement.removeAttribute('data-window'); });
      await expect.poll(() => drawsIn(page, 300)).toBeGreaterThan(0);
    });

    test('a person who wants no motion gets still pictures', async ({ page }) => {
      await open(page, 'reduce');
      // a poll may redraw once per chart; nothing moves between
      expect(await drawsIn(page, 2000)).toBeLessThan(8);
    });
  });
}

test('the sidebar counts the engines with an update once the offers are on, and nothing before', async ({ page }) => {
  await page.goto('/?scenario=ready&lang=en&theme=dark#/engines');
  await ready(page);
  const mark = page.locator('[data-nav-updates]');
  await page.waitForTimeout(4500);
  await expect(mark).toHaveCount(0);
  await page.getByRole('switch', { name: 'Offer untested versions' }).click();
  await page.getByRole('link', { name: 'Start', exact: true }).click();
  await expect(mark).toContainText('1 update available', { timeout: 8000 });
});
