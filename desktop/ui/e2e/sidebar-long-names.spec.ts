// The sidebar's foot with the names a real PC has: a long GPU name and a long model name must
// truncate inside the sidebar, never widen the cards under the main panel (owner, rc12: "2,3 /" and
// "NVIDIA GeForce RTX 5090 · 16 Threads" cut at the sidebar edge). The fixture's short names hid it.
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Page } from '@playwright/test';
import { ready, settled } from './helpers.ts';

mkdirSync(resolve(import.meta.dirname, '../../../target/agent/shots'), { recursive: true });

async function withLongNames(page: Page): Promise<void> {
  await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as {
      dashboard: () => Promise<{ gpu: Record<string, unknown> | null; status: { model: string }; models: { models: ({ key: string } & Record<string, unknown>)[] } }>;
      push: (event: unknown) => void;
    };
    const dashboard = await api.dashboard();
    // The running model's long name widens the cards' shared column unless that column may shrink.
    const running = dashboard.status.model;
    const models = dashboard.models.models.map((row) => (row.key === running ? { ...row, display_name: 'HB · Swift 1.5 IQ3_S Strata · 262K · Vision' } : row));
    api.push({
      kind: 'dashboard',
      dashboard: { ...dashboard, gpu: { ...dashboard.gpu, name: 'NVIDIA GeForce RTX 5090 Founders Edition' }, models: { ...dashboard.models, models } },
    });
  });
}

for (const size of [{ width: 1280, height: 860 }, { width: 2000, height: 1100 }]) {
  test(`the sidebar foot stays inside the sidebar with long names at ${String(size.width)}`, async ({ page }) => {
    await page.setViewportSize(size);
    await page.goto('/?scenario=ready&lang=de&theme=dark#/');
    await ready(page);
    await withLongNames(page);
    await settled(page);
    const outside = await page.evaluate(() => {
      const sidebar = document.querySelector('nav')?.closest('aside') ?? document.querySelector('aside');
      if (sidebar === null) return ['no sidebar'];
      const edge = sidebar.getBoundingClientRect().right;
      const found: string[] = [];
      for (const element of sidebar.querySelectorAll<HTMLElement>('a, p, span, b, div')) {
        const box = element.getBoundingClientRect();
        if (box.width > 0 && box.right > edge + 0.5) found.push(`${element.tagName} ${element.textContent.slice(0, 30)} ${String(Math.round(box.right - edge))}px`);
      }
      return found;
    });
    expect(outside).toEqual([]);
    // The hardware line wraps instead of cutting (owner, rc13): a real card's long name is shown whole
    // over two lines at most, the thread count stays one piece, and the whole line names itself on hover.
    const line = page.locator('aside [data-hardware-line]');
    await expect(line).toHaveAttribute('title', /NVIDIA GeForce RTX 5090 Founders Edition/);
    const shown = await line.evaluate((element) => {
      const name = element.querySelector<HTMLElement>('[data-hardware-gpu]');
      if (name === null) throw new Error('no [data-hardware-gpu]');
      // The threads stand on the processor's line, after its name (rc15).
      const row = element.querySelector<HTMLElement>('[data-hardware-cpu]');
      if (row === null) throw new Error('no [data-hardware-cpu]');
      const threads = row.lastElementChild as HTMLElement;
      // The separating dot is drawn left of the thread count: on a line of its own it lies outside the box.
      const dotInside = threads.getBoundingClientRect().left - row.getBoundingClientRect().left > 1;
      const cpu = row.firstElementChild as HTMLElement;
      const ownLine = threads.getBoundingClientRect().top >= cpu.getBoundingClientRect().bottom - 1;
      return { clamped: name.scrollHeight > name.clientHeight + 1, threadsLines: Math.round(threads.getBoundingClientRect().height / 16), dotShown: dotInside, ownLine };
    });
    expect(shown.clamped).toBe(false);
    expect(shown.threadsLines).toBe(1);
    // Either the count shares a line and the dot separates, or it has a line of its own and no dot.
    expect(shown.dotShown).toBe(!shown.ownLine);
  });
}

test('only an extreme GPU name ends in an ellipsis, after two lines', async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 860 });
  await page.goto('/?scenario=ready&lang=de&theme=dark#/');
  await ready(page);
  await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as {
      dashboard: () => Promise<{ gpu: Record<string, unknown> | null }>;
      push: (event: unknown) => void;
    };
    const dashboard = await api.dashboard();
    const name = 'NVIDIA GeForce RTX 5090 Founders Edition with a vendor suffix that goes on and on past any sidebar';
    api.push({ kind: 'dashboard', dashboard: { ...dashboard, gpu: { ...dashboard.gpu, name } } });
  });
  await settled(page);
  const name = page.locator('aside [data-hardware-gpu]');
  const box = await name.evaluate((element) => ({ clamped: element.scrollHeight > element.clientHeight + 1, lines: Math.round(element.clientHeight / 16) }));
  expect(box).toEqual({ clamped: true, lines: 2 });
});

// SB1: a lent card adds a part to the card's bar, a word to the legend and the holder to the tooltip.
// A holder has the name its program has: a long one must stay inside the sidebar (the legend names
// the loan in one word, the holder is only in the tooltip) and the tooltip shows it whole, wrapped.
const LONG_HOLDER = 'nightly-render-farm-batch-scheduler-with-a-very-long-holder-name';

async function withLongHolder(page: Page): Promise<void> {
  await page.evaluate(async (holder) => {
    const api = Reflect.get(window, 'ibFixture') as {
      dashboard: () => Promise<{
        gpu: { processes: { lease_holder?: string }[] };
        status: { lease: { holders: { holder: string }[] } };
      }>;
      push: (event: unknown) => void;
    };
    const dashboard = await api.dashboard();
    for (const lease of dashboard.status.lease.holders) lease.holder = holder;
    for (const process of dashboard.gpu.processes) if (process.lease_holder !== undefined) process.lease_holder = holder;
    api.push({ kind: 'dashboard', dashboard });
  }, LONG_HOLDER);
}

for (const size of [{ width: 1280, height: 860 }, { width: 2000, height: 1100 }, { width: 940, height: 860 }]) {
  test(`a lent card with a long holder name stays inside the sidebar and its tooltip at ${String(size.width)}`, async ({ page }) => {
    await page.setViewportSize(size);
    await page.goto('/?scenario=borrower&lang=de&theme=dark#/');
    await ready(page);
    await withLongHolder(page);
    await settled(page);
    const card = page.locator('aside [data-meter="resources"]');
    await expect(card.locator('[data-meter-loan]')).toHaveCount(1);
    const outside = await page.evaluate(() => {
      const sidebar = document.querySelector('aside');
      if (sidebar === null) return ['no sidebar'];
      const edge = sidebar.getBoundingClientRect().right;
      const found: string[] = [];
      for (const element of sidebar.querySelectorAll<HTMLElement>('a, p, span, b, i, div')) {
        if (element.closest('.sr-only') !== null) continue;
        const box = element.getBoundingClientRect();
        if (box.width > 0 && box.right > edge + 0.5) found.push(`${element.tagName} ${element.textContent.slice(0, 30)} ${String(Math.round(box.right - edge))}px`);
      }
      return found;
    });
    expect(outside).toEqual([]);

    await card.hover();
    const tip = page.getByRole('tooltip').first();
    await expect(tip).toContainText(`${LONG_HOLDER} (Ausleihe)`);
    const shown = await tip.evaluate((element) => {
      const row = [...element.querySelectorAll<HTMLElement>('li')].find((item) => item.textContent.includes('Ausleihe'));
      if (row === undefined) throw new Error('no loan row in the tooltip');
      const label = row.firstElementChild as HTMLElement;
      const box = element.getBoundingClientRect();
      return {
        // The label is shown whole: wrapped over lines, never cut by an ellipsis or a box edge.
        cut: label.scrollWidth > label.clientWidth + 1 || label.scrollHeight > label.clientHeight + 1,
        lines: Math.round(label.getBoundingClientRect().height / 16),
        insideWindow: box.left >= 0 && box.right <= window.innerWidth && box.top >= 0 && box.bottom <= window.innerHeight,
        value: row.lastElementChild?.textContent ?? '',
        // The figure keeps its line: the label wraps, the number never breaks inside itself.
        valueLines: Math.round((row.lastElementChild?.getBoundingClientRect().height ?? 0) / 16),
      };
    });
    expect(shown.cut).toBe(false);
    expect(shown.lines).toBeGreaterThan(1);
    expect(shown.insideWindow).toBe(true);
    expect(shown.value).toBe('26,3');
    expect(shown.valueLines).toBe(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: resolve(import.meta.dirname, `../../../target/agent/shots/sb1-long-holder-${String(size.width)}.png`) });
  });
}
