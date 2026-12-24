import { expect, test, type Locator, type Page } from '@playwright/test';

import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { niceAxis } from '../src/components/charts/path.ts';
import { overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// The Activity charts of the fixture build (uPlot): a drag across one chart zooms every Activity time
// chart to the selected span and names it in the head; a zoomed chart carries its own toolbar above
// the plot (the span, ‹ ⊖ › ✕) that widens the window, moves it by half a span and ends the zoom;
// Ctrl + wheel zooms around the pointer while a plain wheel scrolls the page; Shift + drag, Shift +
// wheel and a sideways swipe move the window of both charts, clamped to the data; "-" steps out,
// Shift + an arrow moves, Esc and double-click and "Reset zoom" end it; before the first zoom a quiet
// hint under the chart says how to zoom, and the toolbar says how to move it once zoomed;
// one hover shows a tooltip on both charts (synced cursor); the y axis re-fits; the speed card
// draws samples as muted points under a median trend, whose live window names itself in the legend;
// the chart fills its card (min 180 px, no dead band under the legend) and follows the window.
// Review screenshots (dark/light, EN/DE, 1280 x 860 and 2000 x 1100, last hour / zoomed / tooltip)
// go to target/agent/shots/ac1-*.png, the AA5 ones (hint, zoomed toolbar) to aa5-*.png. The noisy
// hour is the fixture's `?speed=noisy`.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

/** Opens the Activity page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string, theme: 'dark' | 'light' = 'dark', lang: (typeof LANGS)[number] = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}&lang=${lang}#/activity`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const card = (page: Page, name: string): Locator => page.locator(`section[aria-labelledby="activity-${name}"]`);

/** One Activity time chart, by its test id. */
const chart = (page: Page, id: 'speed' | 'energy'): Locator => page.locator(`[data-chart-id="${id}"]`);

/** The x window a chart draws, from the DOM (a spec reads it, no uPlot internals). */
async function windowOf(page: Page, id: 'speed' | 'energy'): Promise<[number, number]> {
  const el = chart(page, id);
  return [Number(await el.getAttribute('data-x-from')), Number(await el.getAttribute('data-x-to'))];
}

/**
 * Drags a span across a chart, as shares of its width. The default is the first burst of the noisy
 * hour (3 % to 20 %): samples, a trend and a peak. `IDLE` is the long quiet stretch between the bursts.
 */
async function dragZoom(page: Page, id: 'speed' | 'energy', from = 0.03, to = 0.2): Promise<void> {
  const box = await chart(page, id).boundingBox();
  expect(box).not.toBeNull();
  const y = (box?.y ?? 0) + (box?.height ?? 0) / 2;
  await page.mouse.move((box?.x ?? 0) + (box?.width ?? 0) * from, y);
  await page.mouse.down();
  await page.mouse.move((box?.x ?? 0) + (box?.width ?? 0) * ((from + to) / 2), y, { steps: 6 });
  await page.mouse.move((box?.x ?? 0) + (box?.width ?? 0) * to, y, { steps: 6 });
  await page.mouse.up();
}

/** The drag over the quiet stretch of the noisy hour, where nothing was measured. */
const IDLE: [number, number] = [0.3, 0.6];

/**
 * What a chart drew, as it publishes it on its host (the axis is canvas text, so there is no DOM to
 * read): the ticks and the labels written beside them, the y scale's top, what the visible window holds.
 */
async function drawn(page: Page, id: 'speed' | 'energy') {
  const host = chart(page, id);
  const number = async (name: string): Promise<number> => Number(await host.getAttribute(name));
  return {
    ticks: ((await host.getAttribute('data-y-ticks')) ?? '').split(',').map(Number),
    labels: ((await host.getAttribute('data-y-labels')) ?? '').split('|'),
    yMax: await number('data-y-max'),
    samples: await number('data-view-samples'),
    highest: await number('data-view-max'),
    breaks: await number('data-line-breaks'),
  };
}

/** The noisy hour: bursts of 0–230 tok/s with idle gaps (peak 227.5). `requests=off` is the
 *  engine that reports nothing of its own, so the 5-second samples of the ring are what the
 *  charts draw: AA6 moved the chart to one dot per request wherever the engine has them. */
const NOISY = 'scenario=ready&speed=noisy&requests=off';

/** The window a chart shows, in whole seconds. */
async function spanOfWindow(page: Page, id: 'speed' | 'energy'): Promise<number> {
  const [from, to] = await windowOf(page, id);
  return Math.round((to - from) / 1000);
}

/** One button of a chart's own zoom toolbar, by its accessible name. */
function toolbarButton(page: Page, id: 'speed' | 'energy', name: string): Locator {
  return card(page, id).locator('[data-zoom-toolbar]').getByRole('button', { name, exact: true });
}


test.describe('the charts on the noisy hour', () => {
  test('a drag zooms both charts to the span, names it in the head, and Reset restores', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, NOISY);
    const fullSpeed = await windowOf(page, 'speed');
    expect((await windowOf(page, 'energy'))[1] - (await windowOf(page, 'energy'))[0]).toBeGreaterThan(50 * 60_000);

    await dragZoom(page, 'speed');
    await expect(page.locator('[data-zoom-span]')).toBeVisible();
    const zoomed = await windowOf(page, 'speed');
    expect(zoomed[1] - zoomed[0]).toBeLessThan(fullSpeed[1] - fullSpeed[0]);
    // The y axis re-fits to what the visible window holds: 0 to the nice ceiling of its highest value.
    const fitted = await drawn(page, 'speed');
    expect(fitted.samples).toBeGreaterThan(20);
    expect(fitted.yMax).toBe(niceAxis(fitted.highest).max);
    expect(fitted.yMax).toBeLessThanOrEqual(250);
    // Both charts share the window.
    expect(await windowOf(page, 'energy')).toEqual(zoomed);
    // Zoomed, the ends under each chart name the span's own times, not "1 h ago" / "Now".
    const speedCard = page.getByRole('region', { name: /Answer speed/ });
    await expect(speedCard).toBeVisible();
    await expect(speedCard.locator('[data-chart-end]').or(speedCard.getByText(/^\d{2}:\d{2}/)).first()).toBeVisible();
    await expect(speedCard.getByText('1 h ago', { exact: true })).toHaveCount(0);
    await expect(speedCard.getByText('Now', { exact: true })).toHaveCount(0);

    await page.getByRole('button', { name: 'Reset zoom' }).click();
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
    const reset = await windowOf(page, 'speed');
    expect(reset[1] - reset[0]).toBeGreaterThanOrEqual(59 * 60_000);
    const energyReset = await windowOf(page, 'energy');
    expect(energyReset[1] - energyReset[0]).toBeGreaterThanOrEqual(50 * 60_000);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('the head shows the span in the window time format; German says "Zoom zurücksetzen"', async ({ page }) => {
    await open(page, NOISY, 'dark', 'de');
    await dragZoom(page, 'speed');
    await expect(page.locator('[data-zoom-span]')).toHaveText(/\d{2}:\d{2}–\d{2}:\d{2}/);
    await page.getByRole('button', { name: 'Zoom zurücksetzen' }).click();
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
  });

  test('double-click resets the zoom, and Esc resets it from the keyboard', async ({ page }) => {
    await open(page, NOISY);
    const full = await windowOf(page, 'speed');
    await dragZoom(page, 'speed');
    expect(await windowOf(page, 'speed')).not.toEqual(full);
    await chart(page, 'speed').dblclick();
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
    const back = await windowOf(page, 'speed');
    expect(back[1] - back[0]).toBeGreaterThanOrEqual(full[1] - full[0] - 60_000);

    await dragZoom(page, 'speed');
    await expect(page.locator('[data-zoom-span]')).toBeVisible();
    await chart(page, 'speed').press('Escape');
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
  });

  test('the chart is focusable with a label, and arrows move the cursor by a sample', async ({ page }) => {
    await open(page, NOISY);
    const image = card(page, 'speed').getByRole('img');
    await expect(image).toHaveAttribute('aria-label', /Answer speed/);
    await chart(page, 'speed').focus();
    await chart(page, 'speed').press('ArrowRight');
    await expect(card(page, 'speed').locator('.ib-chart-tip')).toBeVisible();
    await chart(page, 'speed').press('ArrowRight');
    await expect(card(page, 'speed').locator('.ib-chart-tip')).toBeVisible();
  });

  test('picking a range preset resets the zoom', async ({ page }) => {
    await open(page, NOISY);
    await dragZoom(page, 'speed');
    await expect(page.locator('[data-zoom-span]')).toBeVisible();
    await page.locator('[role="radiogroup"] button[role="radio"][value="m5"]').click();
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
    const window = await windowOf(page, 'speed');
    expect(window[1] - window[0]).toBeLessThan(6 * 60_000);
  });

  test('one hover shows a tooltip on both charts, with the moment and the values', async ({ page }) => {
    await open(page, NOISY);
    // Hover the fixture's peak sample (227.5): find its slot in the history the page reads.
    const peak = await page.evaluate(async () => {
      const fixture = Reflect.get(window, 'ibFixture') as { telemetryHistory: () => Promise<{ samples: { t_ms: number; decode_tps: number | null }[] }> };
      const history = await fixture.telemetryHistory();
      let best = 0;
      let at = 0;
      history.samples.forEach((sample, index) => {
        const value = sample.decode_tps ?? 0;
        if (value > best) {
          best = value;
          at = index;
        }
      });
      return { atMs: history.samples[at]?.t_ms ?? 0, best };
    });
    expect(peak.best).toBe(227.5);
    const box = await chart(page, 'speed').boundingBox();
    expect(box).not.toBeNull();
    const plotW = (box?.width ?? 0) - 44;
    const [from, to] = await windowOf(page, 'speed');
    await page.mouse.move((box?.x ?? 0) + ((peak.atMs - from) / (to - from)) * plotW, (box?.y ?? 0) + (box?.height ?? 0) / 2, { steps: 4 });
    const speedTip = card(page, 'speed').locator('.ib-chart-tip');
    const energyTip = card(page, 'energy').locator('.ib-chart-tip');
    await expect(speedTip).toBeVisible();
    await expect(energyTip).toBeVisible();
    await expect(speedTip).toContainText('227.5');
    await expect(speedTip).toContainText('tokens/s');
    await expect(speedTip.locator('.ib-chart-tip-time')).toContainText(/\d{2}:\d{2}:\d{2}/);
    await expect(energyTip).toContainText(/W/);
  });

  test('a moment with no sample reads "no data" in the tooltip', async ({ page }) => {
    await open(page, NOISY);
    // The idle gap around sample 384 of the seeded hour, between two bursts.
    const box = await chart(page, 'speed').boundingBox();
    const plotW = (box?.width ?? 0) - 44;
    await page.mouse.move((box?.x ?? 0) + (384 / 719) * plotW, (box?.y ?? 0) + (box?.height ?? 0) / 2, { steps: 4 });
    const speedTip = card(page, 'speed').locator('.ib-chart-tip');
    await expect(speedTip).toBeVisible();
    await expect(speedTip).toContainText('no data');
  });

  test('the legend names the trend with its live window and the samples; the window follows a zoom', async ({ page }) => {
    await open(page, NOISY);
    await expect(card(page, 'speed')).toContainText('Trend (median, 2 min)');
    // AA6 names the dots for what they are here: the 5-second samples over wall-clock time, a
    // throughput, shown only because this engine reports nothing of its own per request.
    await expect(card(page, 'speed')).toContainText('Throughput (5 s mean)');
    await dragZoom(page, 'speed', 0.44, 0.56); // a ~7 min window: the trend switches to 30 s
    await expect(card(page, 'speed')).toContainText('Trend (median, 30 s)');
  });

  test('the axis fits the data: the hour peaks at 250, not 300', async ({ page }) => {
    await open(page, NOISY);
    // The axis ceiling the chart computed for the visible data (canvas text, so read from the DOM hook).
    await expect(chart(page, 'speed')).toHaveAttribute('data-y-max', '250');
  });

  test('the chart fills its card (no dead band under the legend), keeps 180 px, and follows the window', async ({ page }) => {
    await open(page, NOISY);
    await page.setViewportSize({ width: 1280, height: 860 });
    await settled(page);
    const chartBox = await chart(page, 'speed').boundingBox();
    const cardBox = await card(page, 'speed').boundingBox();
    expect(chartBox).not.toBeNull();
    expect(cardBox).not.toBeNull();
    expect(chartBox?.height ?? 0).toBeGreaterThanOrEqual(180);
    // The legend, not empty space, sits under the chart: the chart takes the card's free height.
    expect(chartBox?.height ?? 0).toBeGreaterThan((cardBox?.height ?? 0) * 0.35);
    // The legend follows the chart directly, and the card ends near the legend (no dead band).
    const legend = card(page, 'speed').locator('div.mt-2\\.5').last();
    const legendBox = await legend.boundingBox();
    expect(legendBox).not.toBeNull();
    expect(legendBox?.y ?? 0).toBeGreaterThanOrEqual((chartBox?.y ?? 0) + (chartBox?.height ?? 0) - 1);
    expect(legendBox?.y ?? 0).toBeLessThan((chartBox?.y ?? 0) + (chartBox?.height ?? 0) + 40);
    expect((cardBox?.y ?? 0) + (cardBox?.height ?? 0) - ((legendBox?.y ?? 0) + (legendBox?.height ?? 0))).toBeLessThan(60);
    // The owner's "so much empty space towards 300": the axis ceiling hugs the data (250 for a 227.5 peak).
    await expect(chart(page, 'speed')).toHaveAttribute('data-y-max', '250');
    const before = chartBox?.width ?? 0;
    await page.setViewportSize({ width: 2000, height: 1100 });
    await settled(page);
    expect((await chart(page, 'speed').boundingBox())?.width ?? 0).toBeGreaterThan(before);
  });

  test('every y tick has one label: unique, one number, in the window number format', async ({ page }) => {
    for (const lang of ['en', 'de'] as const) {
      await open(page, NOISY, 'dark', lang);
      for (const id of ['speed', 'energy'] as const) {
        for (const zoomed of [false, true]) {
          if (zoomed) await dragZoom(page, id);
          const { ticks, labels } = await drawn(page, id);
          const where = `${id} ${lang}${zoomed ? ' zoomed' : ''}`;
          expect(labels.length, where).toBe(ticks.length);
          expect(new Set(labels).size, where).toBe(labels.length);
          // "250", never "250,25" or "200,200": the label parses to its own tick.
          for (const [index, label] of labels.entries()) {
            expect(label, where).toMatch(/^\d+(?:[.,]\d+)?$/);
            expect(Number(label.replace(',', '.')), where).toBe(ticks[index]);
          }
        }
      }
    }
  });

  test('the plot is drawn on the scale of its axis: 0 to the top tick, which fits the visible data', async ({ page }) => {
    await open(page, NOISY);
    for (const id of ['speed', 'energy'] as const) {
      for (const zoomed of [false, true]) {
        if (zoomed) await dragZoom(page, id);
        // The axis eases to a new ceiling: read it where it has come to rest.
        await expect.poll(async () => { const now = await drawn(page, id); return now.yMax === now.ticks.at(-1); }).toBe(true);
        const { ticks, yMax, highest, samples } = await drawn(page, id);
        const where = `${id}${zoomed ? ' zoomed' : ''}`;
        expect(samples, where).toBeGreaterThan(0);
        expect(ticks[0], where).toBe(0);
        // The scale the line is drawn on ends where the axis does, and that is the nice ceiling of the data.
        expect(yMax, where).toBe(ticks.at(-1));
        expect(yMax, where).toBe(niceAxis(highest).max);
        // Nothing runs out of the plot, and the frame is not mostly empty either.
        expect(highest, where).toBeLessThan(yMax);
        expect(highest, where).toBeGreaterThan(yMax * 0.5);
        // The ticks are evenly spaced, so the grid lines are too.
        const step = (ticks[1] ?? 0) - (ticks[0] ?? 0);
        for (const [index, tick] of ticks.entries()) expect(tick, where).toBeCloseTo(index * step, 9);
      }
    }
  });

  test('the trend breaks over idle time: no line across a stretch with no samples', async ({ page }) => {
    await open(page, NOISY);
    // The hour has quiet stretches of 15 min and more between its bursts: the trend is cut there.
    expect((await drawn(page, 'speed')).breaks).toBeGreaterThanOrEqual(2);
  });

  test('a zoom into a burst keeps its samples and trend and re-fits the y axis; one into the quiet reads "no data"', async ({ page }) => {
    await open(page, NOISY);
    const full = await drawn(page, 'speed');
    await dragZoom(page, 'speed');
    const burst = await drawn(page, 'speed');
    expect(burst.samples).toBeGreaterThan(20);
    expect(burst.highest).toBeGreaterThan(100);
    expect(burst.yMax).toBe(niceAxis(burst.highest).max);
    expect(burst.samples).toBeLessThan(full.samples);
    await expect(card(page, 'speed').locator('[data-chart-empty]')).toHaveCount(0);
    // The tooltip names a value of that span.
    const box = await chart(page, 'speed').boundingBox();
    await page.mouse.move((box?.x ?? 0) + 0.4 * ((box?.width ?? 0) - 44), (box?.y ?? 0) + (box?.height ?? 0) / 2, { steps: 4 });
    await expect(card(page, 'speed').locator('.ib-chart-tip')).toContainText(/tokens\/s|Trend/);

    await page.getByRole('button', { name: 'Reset zoom' }).click();
    await dragZoom(page, 'speed', IDLE[0], IDLE[1]);
    await expect(page.locator('[data-zoom-span]')).toBeVisible();
    expect((await drawn(page, 'speed')).samples).toBe(0);
    // The frame stays and says so, in the chart, instead of going blank.
    await expect(card(page, 'speed').locator('[data-chart-empty]')).toHaveText('no data');
    await expect(card(page, 'energy').locator('[data-chart-empty]')).toHaveCount(0);
    const idle = await chart(page, 'speed').boundingBox();
    await page.mouse.move((idle?.x ?? 0) + 0.4 * ((idle?.width ?? 0) - 44), (idle?.y ?? 0) + (idle?.height ?? 0) / 2, { steps: 4 });
    await expect(card(page, 'speed').locator('.ib-chart-tip')).toContainText('no data');
  });

  test('the table toggle sits in the legend row, clear of the end labels', async ({ page }) => {
    for (const lang of ['en', 'de'] as const) {
      await open(page, NOISY, 'dark', lang);
      for (const name of ['speed', 'energy'] as const) {
        const section = card(page, name);
        await chart(page, name).hover();
        const toggle = section.getByRole('button', { name: lang === 'en' ? 'Show as table' : 'Als Tabelle' });
        await expect(toggle).toBeVisible();
        const toggleBox = await toggle.boundingBox();
        const labels = await section.locator('.ib-chart-ends span').all();
        expect(labels).toHaveLength(2);
        for (const label of labels) {
          const labelBox = await label.boundingBox();
          // No overlap: the toggle starts below the labels' bottom edge (or beside them, never over them).
          const apart = (toggleBox?.y ?? 0) >= (labelBox?.y ?? 0) + (labelBox?.height ?? 0) - 0.5;
          expect(apart, `${name} ${lang}`).toBe(true);
        }
        // It is at the right end of the legend row: right edge of the card body, level with the legend.
        const legendBox = await section.locator('div.mt-2\\.5').first().boundingBox();
        expect(toggleBox?.y ?? 0).toBeGreaterThanOrEqual((legendBox?.y ?? 0) - 8);
        expect((toggleBox?.x ?? 0) + (toggleBox?.width ?? 0)).toBeGreaterThan((legendBox?.x ?? 0) + (legendBox?.width ?? 0) - 1);
      }
    }
  });

  test('the tooltip and its dot stay inside the chart, at the left and right edges too', async ({ page }) => {
    await open(page, NOISY);
    const host = await chart(page, 'speed').boundingBox();
    expect(host).not.toBeNull();
    const plotW = (host?.width ?? 0) - 44;
    for (const share of [0.005, 0.1, 0.5, 0.99]) {
      await page.mouse.move((host?.x ?? 0) + share * plotW, (host?.y ?? 0) + (host?.height ?? 0) / 2, { steps: 4 });
      const tip = card(page, 'speed').locator('.ib-chart-tip');
      await expect(tip).toBeVisible();
      const box = await tip.boundingBox();
      expect(box?.x ?? 0, `at ${String(share)}`).toBeGreaterThanOrEqual((host?.x ?? 0) - 0.5);
      expect((box?.x ?? 0) + (box?.width ?? 0), `at ${String(share)}`).toBeLessThanOrEqual((host?.x ?? 0) + plotW + 0.5);
      expect(box?.y ?? 0, `at ${String(share)}`).toBeGreaterThanOrEqual((host?.y ?? 0) - 0.5);
    }
    // On a burst the line has a value: its dot is drawn, and the crosshair is a vertical hairline only.
    await page.mouse.move((host?.x ?? 0) + 0.1 * plotW, (host?.y ?? 0) + (host?.height ?? 0) / 2, { steps: 4 });
    await expect(card(page, 'speed').locator('.ib-chart-dot')).toBeVisible();
    await expect(card(page, 'speed').locator('.u-cursor-y')).toHaveCount(0);
  });

  test('no overflow, axe clean, no console noise, at both window sizes', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    for (const size of [{ width: 1280, height: 860 }, { width: 2000, height: 1100 }]) {
      await page.setViewportSize(size);
      for (const lang of ['en', 'de'] as const) {
        for (const theme of THEMES) {
          await open(page, NOISY, theme, lang);
          expect(await overflow(page), `${lang} ${theme} ${String(size.width)}`).toBeLessThanOrEqual(0);
          expect(await seriousViolations(page), `${lang} ${theme} ${String(size.width)}`).toEqual([]);
          await settled(page);
        }
      }
    }
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
});

test.describe('the way out of a zoom, and the way to move it (AA5)', () => {
  /** Shift + drag across a chart: the window moves with the pointer, and no selection band is drawn. */
  async function shiftDrag(page: Page, id: 'speed' | 'energy', from: number, to: number): Promise<void> {
    const box = await chart(page, id).boundingBox();
    expect(box).not.toBeNull();
    const y = (box?.y ?? 0) + (box?.height ?? 0) / 2;
    await page.keyboard.down('Shift');
    await page.mouse.move((box?.x ?? 0) + (box?.width ?? 0) * from, y);
    await page.mouse.down();
    await page.mouse.move((box?.x ?? 0) + (box?.width ?? 0) * to, y, { steps: 8 });
    await page.mouse.up();
    await page.keyboard.up('Shift');
  }

  /** The wheel over a chart's plot, at a share of its width. */
  async function wheelOver(page: Page, id: 'speed' | 'energy', at: number, deltaY: number, deltaX = 0): Promise<void> {
    const box = await chart(page, id).boundingBox();
    expect(box).not.toBeNull();
    await page.mouse.move((box?.x ?? 0) + at * ((box?.width ?? 0) - 44), (box?.y ?? 0) + (box?.height ?? 0) / 2, { steps: 4 });
    await page.mouse.wheel(deltaX, deltaY);
    await settled(page);
  }

  /** The span of the fixture's hour, allowing for the clock the page reads. */
  const seconds = (window: [number, number]): number => Math.round((window[1] - window[0]) / 1000);

  test('a zoomed chart carries its own toolbar: in the card, above the plot, over no data', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, NOISY);
    await dragZoom(page, 'speed');
    for (const id of ['speed', 'energy'] as const) {
      const bar = card(page, id).locator('[data-zoom-toolbar]');
      await expect(bar).toBeVisible();
      await expect(bar).toContainText(/\d{2}:\d{2}–\d{2}:\d{2}/);
      const barBox = await bar.boundingBox();
      const chartBox = await chart(page, id).boundingBox();
      const cardBox = await card(page, id).boundingBox();
      expect(barBox).not.toBeNull();
      expect(chartBox).not.toBeNull();
      expect(cardBox).not.toBeNull();
      // The card's top-right corner, and above the plot: the plot starts below the toolbar, so no
      // button, and no word of the toolbar, lies over the data.
      expect(barBox?.x ?? 0).toBeGreaterThanOrEqual((cardBox?.x ?? 0) - 0.5);
      expect((barBox?.x ?? 0) + (barBox?.width ?? 0)).toBeLessThanOrEqual((cardBox?.x ?? 0) + (cardBox?.width ?? 0) + 0.5);
      expect((barBox?.y ?? 0) + (barBox?.height ?? 0)).toBeLessThanOrEqual((chartBox?.y ?? 0) + 0.5);
      for (const name of ['Move window left', 'Zoom out', 'Move window right', 'Reset']) {
        const button = toolbarButton(page, id, name);
        await expect(button).toBeVisible();
        const box = await button.boundingBox();
        expect((box?.y ?? 0) + (box?.height ?? 0), `${id} ${name}`).toBeLessThanOrEqual((chartBox?.y ?? 0) + 0.5);
        expect((box?.x ?? 0) + (box?.width ?? 0), `${id} ${name}`).toBeLessThanOrEqual((cardBox?.x ?? 0) + (cardBox?.width ?? 0) + 0.5);
        expect(box?.x ?? 0, `${id} ${name}`).toBeGreaterThanOrEqual(cardBox?.x ?? 0);
      }
    }
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('⊖ widens the window, ‹ and › move it by half a span, both ends clamp, ✕ ends the zoom', async ({ page }) => {
    await open(page, NOISY);
    const full = await windowOf(page, 'speed');
    await dragZoom(page, 'speed');
    const zoomed = await spanOfWindow(page, 'speed');
    expect(zoomed).toBeLessThan(15 * 60);

    await toolbarButton(page, 'speed', 'Zoom out').click();
    const out = await windowOf(page, 'speed');
    expect(seconds(out)).toBeGreaterThanOrEqual(zoomed * 2 - 6);
    expect(seconds(out)).toBeLessThanOrEqual(zoomed * 2 + 6);
    expect(await windowOf(page, 'energy')).toEqual(out);

    // One press moves the window by half of what it shows, and keeps its width.
    const before = await windowOf(page, 'speed');
    await toolbarButton(page, 'speed', 'Move window right').click();
    const moved = await windowOf(page, 'speed');
    const half = Math.round((before[1] - before[0]) / 2000);
    expect(Math.round((moved[0] - before[0]) / 1000)).toBeGreaterThan(half - 8);
    expect(Math.round((moved[0] - before[0]) / 1000)).toBeLessThan(half + 8);
    expect(seconds(moved)).toBe(seconds(before));
    expect(await windowOf(page, 'energy')).toEqual(moved);

    // Clamped at the ends: pressing ‹ far past the first sample stops there, at the same width.
    for (let press = 0; press < 9; press += 1) await toolbarButton(page, 'speed', 'Move window left').click();
    const left = await windowOf(page, 'speed');
    expect(Math.abs(left[0] - full[0])).toBeLessThan(15_000);
    expect(seconds(left)).toBe(seconds(before));
    for (let press = 0; press < 12; press += 1) await toolbarButton(page, 'speed', 'Move window right').click();
    const right = await windowOf(page, 'speed');
    expect(right[1]).toBeGreaterThanOrEqual(full[1] - 15_000);
    expect(seconds(right)).toBe(seconds(before));

    // ✕: the zoom is over, the toolbar with it.
    await toolbarButton(page, 'speed', 'Reset').click();
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
    await expect(card(page, 'speed').locator('[data-zoom-toolbar]')).toHaveCount(0);
    const reset = await windowOf(page, 'speed');
    expect(reset[1] - reset[0]).toBeGreaterThanOrEqual(59 * 60_000);
  });

  test('a zoom out that reaches the whole window ends the zoom', async ({ page }) => {
    await open(page, NOISY);
    await dragZoom(page, 'speed', 0.2, 0.7); // 30 min of the hour
    const wide = await spanOfWindow(page, 'speed');
    expect(wide).toBeGreaterThan(25 * 60);
    await toolbarButton(page, 'speed', 'Zoom out').click();
    await expect(card(page, 'speed').locator('[data-zoom-toolbar]')).toHaveCount(0);
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
    const full = await windowOf(page, 'speed');
    expect(full[1] - full[0]).toBeGreaterThanOrEqual(59 * 60_000);
  });

  test('Ctrl + wheel zooms in around the pointer and out again; a plain wheel scrolls the page', async ({ page }) => {
    await open(page, NOISY);
    const full = await windowOf(page, 'speed');
    const at = 0.25;
    const atMs = full[0] + at * (full[1] - full[0]);
    await page.keyboard.down('Control');
    await wheelOver(page, 'speed', at, -100);
    await expect(page.locator('[data-zoom-span]')).toBeVisible();
    const in1 = await windowOf(page, 'speed');
    const span1 = in1[1] - in1[0];
    expect(span1).toBeLessThan((full[1] - full[0]) * 0.7);
    expect(span1).toBeGreaterThan((full[1] - full[0]) * 0.3);
    // The moment under the pointer stays under it: the same share of the window it was.
    expect((atMs - in1[0]) / span1).toBeGreaterThan(at - 0.07);
    expect((atMs - in1[0]) / span1).toBeLessThan(at + 0.07);
    await wheelOver(page, 'speed', at, -100);
    const in2 = await windowOf(page, 'speed');
    expect(in2[1] - in2[0]).toBeLessThan(span1 * 0.8);
    expect(await windowOf(page, 'energy')).toEqual(in2);
    // Back out, and at the whole window the zoom ends by itself.
    await wheelOver(page, 'speed', at, 400);
    await page.keyboard.up('Control');
    await expect(card(page, 'speed').locator('[data-zoom-toolbar]')).toHaveCount(0);
    const wide = await windowOf(page, 'speed');
    expect(wide[1] - wide[0]).toBeGreaterThanOrEqual(59 * 60_000);

    // A plain wheel is the page's: the window stays as it is, the page moves. Chromium animates a
    // wheel scroll, so the position is polled, not read once.
    const main = page.locator('main');
    expect(await main.evaluate((el) => el.scrollTop)).toBe(0);
    await wheelOver(page, 'speed', at, 300);
    await expect.poll(() => main.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    expect(await windowOf(page, 'speed')).toEqual(wide);
  });

  test('Shift + drag, Shift + wheel and a sideways swipe move the window of both charts; a plain drag still selects', async ({ page }) => {
    await open(page, NOISY);
    await dragZoom(page, 'speed', 0.35, 0.55);
    const start = await windowOf(page, 'speed');
    const span = start[1] - start[0];

    // Shift + drag: the window slides with the pointer, its span kept, no selection band drawn.
    await shiftDrag(page, 'speed', 0.7, 0.35);
    const dragged = await windowOf(page, 'speed');
    expect(dragged[0]).toBeGreaterThan(start[0] + 30_000);
    expect(Math.abs(dragged[1] - dragged[0] - span)).toBeLessThan(6000);
    expect(await windowOf(page, 'energy')).toEqual(dragged);
    expect(await page.locator('.u-select').first().evaluate((el) => el.style.width)).toBe('0px');

    // The hand of a grab: Shift over the plot of a zoomed chart.
    const box = await chart(page, 'speed').boundingBox();
    await page.keyboard.down('Shift');
    await page.mouse.move((box?.x ?? 0) + 0.4 * ((box?.width ?? 0) - 44), (box?.y ?? 0) + (box?.height ?? 0) / 2, { steps: 4 });
    await expect(chart(page, 'speed')).toHaveAttribute('data-pan-cursor', 'grab');
    await page.keyboard.up('Shift');
    await expect(chart(page, 'speed')).toHaveAttribute('data-pan-cursor', '');

    // Shift + wheel moves the same window, both charts together.
    await page.keyboard.down('Shift');
    await wheelOver(page, 'speed', 0.4, -200);
    await page.keyboard.up('Shift');
    const wheeled = await windowOf(page, 'speed');
    expect(wheeled[0]).toBeGreaterThan(dragged[0] + 30_000);
    expect(Math.abs(wheeled[1] - wheeled[0] - span)).toBeLessThan(6000);
    expect(await windowOf(page, 'energy')).toEqual(wheeled);

    // A swipe to the left on a touchpad (a horizontal wheel) moves it the other way.
    await wheelOver(page, 'speed', 0.4, 0, 400);
    const swiped = await windowOf(page, 'speed');
    expect(swiped[0]).toBeLessThan(wheeled[0] - 30_000);
    expect(await windowOf(page, 'energy')).toEqual(swiped);

    // A plain drag is still the zoom selection: it opens a narrower window.
    await dragZoom(page, 'speed', 0.1, 0.3);
    const selected = await windowOf(page, 'speed');
    expect(selected[1] - selected[0]).toBeLessThan(swiped[1] - swiped[0]);
    expect(selected[0]).toBeGreaterThanOrEqual(swiped[0]);
  });

  test('a quiet hint under a chart says how to zoom, and the toolbar says how to move it', async ({ page }) => {
    await open(page, NOISY);
    const hint = card(page, 'speed').locator('[data-chart-hint]');
    await expect(hint).toHaveText('Drag to zoom · Ctrl + wheel · Double-click resets');
    expect(await hint.evaluate((el) => getComputedStyle(el).opacity)).toBe('0');
    await chart(page, 'speed').hover();
    await expect(hint).toHaveCSS('opacity', '1');
    await expect(card(page, 'energy').locator('[data-chart-hint]')).toHaveCSS('opacity', '0');

    await dragZoom(page, 'speed');
    await expect(card(page, 'speed').locator('.ib-zoom-hint')).toHaveText('Shift + drag pans');
    await expect(card(page, 'speed').locator('[data-chart-hint]')).toHaveCount(0);
    // The hint comes back with the zoom.
    await toolbarButton(page, 'speed', 'Reset').click();
    await expect(card(page, 'speed').locator('[data-chart-hint]')).toHaveCount(1);
  });

  test('German: the same controls and the same hints in the words of the window', async ({ page }) => {
    await open(page, NOISY, 'dark', 'de');
    const hint = card(page, 'speed').locator('[data-chart-hint]');
    await expect(hint).toHaveText('Ziehen zum Vergrößern · Strg + Mausrad · Doppelklick setzt zurück');
    await chart(page, 'speed').hover();
    await expect(hint).toHaveCSS('opacity', '1');
    await dragZoom(page, 'speed');
    await expect(card(page, 'speed').getByRole('group', { name: 'Zoom-Steuerung' })).toBeVisible();
    await expect(card(page, 'speed').locator('.ib-zoom-hint')).toHaveText('Umschalt + Ziehen verschiebt');
    const wide = await spanOfWindow(page, 'speed');
    await toolbarButton(page, 'speed', 'Herauszoomen').click();
    expect(await spanOfWindow(page, 'speed')).toBeGreaterThanOrEqual(wide * 2 - 6);
    await toolbarButton(page, 'speed', 'Fenster nach rechts').click();
    await toolbarButton(page, 'speed', 'Zurücksetzen').click();
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
    // The head's own way back is untouched: it says "Zoom zurücksetzen", the chart's says "Zurücksetzen".
    await dragZoom(page, 'speed');
    await expect(page.getByRole('button', { name: 'Zoom zurücksetzen' })).toBeVisible();
  });

  test('the keyboard: "-" steps out one, Shift + an arrow moves the window, Esc ends the zoom', async ({ page }) => {
    await open(page, NOISY);
    await dragZoom(page, 'speed', 0.35, 0.55);
    const zoomed = await windowOf(page, 'speed');
    await chart(page, 'speed').focus();

    await page.keyboard.press('Minus');
    const out = await windowOf(page, 'speed');
    expect(seconds(out)).toBeGreaterThan(Math.round(seconds(zoomed) * 1.9));
    expect(seconds(out)).toBeLessThan(Math.round(seconds(zoomed) * 2.15) + 6);

    const half = Math.round((out[1] - out[0]) / 2000);
    await page.keyboard.down('Shift');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.up('Shift');
    const moved = await windowOf(page, 'speed');
    expect(Math.round((moved[0] - out[0]) / 1000)).toBeGreaterThan(half - 8);
    expect(Math.abs(seconds(moved) - seconds(out))).toBeLessThan(6);
    expect(await windowOf(page, 'energy')).toEqual(moved);

    // A plain arrow still moves the cursor over the samples, not the window.
    await chart(page, 'speed').focus();
    await page.keyboard.press('ArrowRight');
    expect(await windowOf(page, 'speed')).toEqual(moved);

    await chart(page, 'speed').press('Escape');
    await expect(page.locator('[data-zoom-span]')).toHaveCount(0);
    const full = await windowOf(page, 'speed');
    expect(full[1] - full[0]).toBeGreaterThanOrEqual(59 * 60_000);
  });

  test('the toolbar and the hint stay clean in a small window, in both languages', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    for (const width of [1280, 800]) {
      await page.setViewportSize({ width, height: 520 });
      for (const lang of ['en', 'de'] as const) {
        for (const zoomed of [false, true]) {
          await open(page, NOISY, 'dark', lang);
          if (zoomed) await dragZoom(page, 'speed');
          await settled(page);
          const where = `${String(width)} ${lang}${zoomed ? ' zoomed' : ''}`;
          expect(await overflow(page), where).toBeLessThanOrEqual(0);
          expect(await seriousViolations(page), where).toEqual([]);
          const cardBox = await card(page, 'speed').boundingBox();
          const chartBox = await chart(page, 'speed').boundingBox();
          const bar = card(page, 'speed').locator('[data-zoom-toolbar]');
          if ((await bar.count()) === 0) continue; // not zoomed: no toolbar to measure
          const box = await bar.boundingBox();
          if (box === null) continue;
          expect(box.y + box.height, where).toBeLessThanOrEqual((chartBox?.y ?? 0) + 0.5);
          expect(box.x + box.width, where).toBeLessThanOrEqual((cardBox?.x ?? 0) + (cardBox?.width ?? 0) + 0.5);
          expect(box.x, where).toBeGreaterThanOrEqual((cardBox?.x ?? 0) - 0.5);
        }
      }
    }
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
});

test.describe('the review screenshots', () => {
  test('Activity last hour, zoomed, tooltip, and light theme, at 1280 x 860 and 2000 x 1100, EN and DE', async ({ page }) => {
    mkdirSync(SHOTS, { recursive: true });
    for (const size of [{ width: 1280, height: 860 }, { width: 2000, height: 1100 }]) {
      await page.setViewportSize(size);
      const tag = String(size.width);
      for (const lang of ['en', 'de'] as const) {
        await open(page, NOISY, 'dark', lang);
        await settled(page);
        await page.screenshot({ path: resolve(SHOTS, `ac1-${tag}-${lang}-dark.png`) });

        await dragZoom(page, 'speed');
        await settled(page);
        await page.screenshot({ path: resolve(SHOTS, `ac1-${tag}-${lang}-zoom.png`) });

        const box = await chart(page, 'speed').boundingBox();
        await page.mouse.move((box?.x ?? 0) + 0.52 * ((box?.width ?? 0) - 44), (box?.y ?? 0) + (box?.height ?? 0) / 2, { steps: 4 });
        await expect(card(page, 'speed').locator('.ib-chart-tip')).toBeVisible();
        await page.screenshot({ path: resolve(SHOTS, `ac1-${tag}-${lang}-tooltip.png`) });
      }
      await open(page, NOISY, 'light', 'en');
      await settled(page);
      await page.screenshot({ path: resolve(SHOTS, `ac1-${tag}-light.png`) });
    }
  });

  test('AA5: the hint before the first zoom, and the zoomed chart with its own toolbar, 1280 x 860 dark DE', async ({ page }) => {
    mkdirSync(SHOTS, { recursive: true });
    await page.setViewportSize({ width: 1280, height: 860 });
    await open(page, NOISY, 'dark', 'de');
    await settled(page);

    // The hint: the pointer over the speed chart, its quiet line under it.
    const box = await chart(page, 'speed').boundingBox();
    await page.mouse.move((box?.x ?? 0) + 0.45 * ((box?.width ?? 0) - 44), (box?.y ?? 0) + (box?.height ?? 0) / 2, { steps: 4 });
    await expect(card(page, 'speed').locator('[data-chart-hint]')).toHaveCSS('opacity', '1');
    await page.screenshot({ path: resolve(SHOTS, 'aa5-1280-de-hint.png') });

    // Zoomed: the toolbar of both charts, the window they share, the hand of a grab while Shift is held.
    await dragZoom(page, 'speed');
    await page.keyboard.down('Shift');
    await page.mouse.move((box?.x ?? 0) + 0.45 * ((box?.width ?? 0) - 44), (box?.y ?? 0) + (box?.height ?? 0) / 2, { steps: 2 });
    await expect(chart(page, 'speed')).toHaveAttribute('data-pan-cursor', 'grab');
    await page.keyboard.up('Shift');
    await settled(page);
    await page.screenshot({ path: resolve(SHOTS, 'aa5-1280-de-zoom.png') });

    // One step out, and the window of a small chart that has to wrap its toolbar.
    await toolbarButton(page, 'speed', 'Herauszoomen').click();
    await settled(page);
    await page.screenshot({ path: resolve(SHOTS, 'aa5-1280-de-out.png') });
    await page.setViewportSize({ width: 800, height: 520 });
    await settled(page);
    await page.screenshot({ path: resolve(SHOTS, 'aa5-800-de-zoom.png') });
  });
});
