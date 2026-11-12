import { expect, test } from '@playwright/test';

import { SWITCH_MS } from '../src/api/fixtureOptions.ts';
import { ready, watch } from './helpers.ts';

// The fixture API as the page sees it: `window.ibFixture` is the API the screens will take. The
// functions below run in the page, so each one reaches it again and shares nothing with this file.
interface Probe {
  dashboard(): Promise<{
    status: { model: string | null };
    models: { models: unknown[] };
    transition: { phase: string } | null;
    sampled_at_ms: number | null;
  }>;
  dispatch(action: unknown): Promise<string>;
  productSnapshot(): Promise<{ jobs: { id: string; status: string }[]; last_error: string | null }>;
  readonly calls: readonly string[];
}

test('the page is marked as sample data and carries its options', async ({ page }) => {
  await page.goto('/?scenario=lease&mode=expert&view=list');
  await ready(page);
  await expect(page.locator('html')).toHaveAttribute('data-sample-data', 'true');
  await expect(page.locator('html')).toHaveAttribute('data-fixture-api', 'ib-fixture-api-sentinel');
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'expert');
  await expect(page.locator('html')).toHaveAttribute('data-view', 'list');
  await expect(page).toHaveTitle(/\(sample data\)$/);
});

test('the API answers from the scenario with the clock moved to now', async ({ page }) => {
  await page.goto('/?scenario=ready');
  await ready(page);
  const before = Date.now();
  const answer = await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as Probe;
    const dashboard = await api.dashboard();
    return {
      model: dashboard.status.model,
      sampled: dashboard.sampled_at_ms ?? 0,
      rows: dashboard.models.models.length,
    };
  });
  expect(answer.model).toBe('strata-swift-1-5-iq3-s');
  expect(answer.rows).toBe(9);
  expect(Math.abs(answer.sampled - before)).toBeLessThan(10_000);
});

test('a switch plays loading, then ready after two seconds', async ({ page }) => {
  await page.goto('/?scenario=stopped-by-user');
  await ready(page);
  const phase = await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as Probe;
    await api.dispatch({
      action: 'control',
      command: { action: 'start_model', model: 'borealis-27b', preset: 'balanced', port: null },
    });
    return (await api.dashboard()).transition?.phase;
  });
  expect(phase).toBe('loading');

  await expect
    .poll(
      () =>
        page.evaluate(async () => (await (Reflect.get(window, 'ibFixture') as Probe).dashboard()).transition?.phase),
      { timeout: SWITCH_MS + 3000 },
    )
    .toBe('ready');
  const after = await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as Probe;
    return {
      model: (await api.dashboard()).status.model,
      jobs: (await api.productSnapshot()).jobs.map((job) => job.status),
    };
  });
  expect(after.model).toBe('borealis-27b');
  expect(after.jobs).toContain('succeeded');
});

test('without a daemon the reads refuse in words and the product still answers', async ({ page }) => {
  await page.goto('/?scenario=daemon-gone');
  await ready(page);
  const answer = await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as Probe;
    try {
      await api.dashboard();
      return { name: 'none', kind: 'none', error: null };
    } catch (error) {
      const failure = error as { name: string; kind: string };
      return { name: failure.name, kind: failure.kind, error: (await api.productSnapshot()).last_error };
    }
  });
  expect(answer.kind).toBe('gone');
  expect(answer.name).toBe('IbError');
  expect(answer.error).not.toBeNull();
});

test('the scenario switcher is absent unless asked for, and moves between scenarios', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await page.goto('/?scenario=ready');
  await ready(page);
  await expect(page.locator('[data-fixture-switcher]')).toHaveCount(0);

  await page.goto('/?scenario=ready&switcher=1');
  await ready(page);
  await expect(page.locator('[data-fixture-switcher]')).toHaveCount(1);
  await page.getByLabel('scenario').selectOption('lease');
  await page.waitForURL(/scenario=lease/);
  await ready(page);
  await expect(page.locator('html')).toHaveAttribute('data-scenario', 'lease');
  expect(seen.problems).toEqual([]);
});

test('the page reports its first paint to the shell, once', async ({ page }) => {
  await page.goto('/?scenario=ready');
  await ready(page);

  await expect
    .poll(() => page.evaluate(() => (Reflect.get(window, 'ibFixture') as Probe).calls.filter((call) => call === 'shell.appReady').length))
    .toBe(1);
});
