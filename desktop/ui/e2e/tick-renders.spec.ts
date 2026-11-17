import { expect, test, type Page } from '@playwright/test';

import { ready } from './helpers.ts';

// What a dashboard tick costs the page, counted in components that render (a count is exact; a
// time is a flake). The shell sends the whole dashboard every second, four times a second while a
// request runs; the store keeps what did not change as the same objects and a screen subscribes to
// the parts it reads (`app/AppContext.tsx`, `lib/share.ts`), so a tick that moves only the clock, or
// the GPU's power and use, renders no screen that does not show them. React calls the DevTools hook on
// every commit, in a production build too; the fibers that did work in a commit are counted from it.
//
// The `live` tick is what a live daemon sends: the leaves it moves at every poll, measured on a
// scratch daemon (`src/api/__tests__/liveTick.ts` lists them and how often each moved). A tick that
// moves the clock alone is not what a daemon sends, and a spec that sends only that holds for a
// page that renders everything at every poll as soon as one more leaf moves (`status` did, through
// `hibernation.idle_ms`). The fixture reads a pushed dashboard through the schema of the event, as the
// window reads the shell's, so a leaf the page does not parse moves nothing here either.

type Change = 'clock' | 'power' | 'live' | 'host' | 'memory' | 'row';

/** The hook, installed before the page's scripts run. */
async function counting(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const state = { recording: false, components: 0, commits: 0 };
    Reflect.set(window, '__renders', state);
    // function component, forward ref, memo, simple memo
    const COMPONENT_TAGS = [0, 11, 14, 15];
    interface Fiber {
      readonly tag: number;
      readonly flags: number;
      readonly child: Fiber | null;
      readonly sibling: Fiber | null;
      readonly alternate: Fiber | null;
    }
    const visit = (first: Fiber | null): void => {
      for (let fiber = first; fiber !== null; fiber = fiber.sibling) {
        const before = fiber.alternate;
        const rendered = before === null || (fiber.flags & 1) === 1;
        if (rendered && COMPONENT_TAGS.includes(fiber.tag)) state.components += 1;
        // A subtree that kept its child was bailed out of whole: nothing in it rendered.
        if (fiber.child !== before?.child) visit(fiber.child);
      }
    };
    const nothing = (): void => undefined;
    Reflect.set(window, '__REACT_DEVTOOLS_GLOBAL_HOOK__', {
      supportsFiber: true,
      isDisabled: false,
      renderers: new Map(),
      inject() {
        return 1;
      },
      checkDCE: nothing,
      onCommitFiberUnmount: nothing,
      onPostCommitFiberRoot: nothing,
      onScheduleFiberRoot: nothing,
      onCommitFiberRoot(_id: number, root: { current: Fiber }) {
        if (!state.recording) return;
        state.commits += 1;
        visit(root.current.child);
      },
    });
  });
}

interface Renders {
  /** Components that rendered, per tick. */
  readonly components: number;
  /** Commits React made, per tick. */
  readonly commits: number;
}

/** Sends `count` dashboards that differ from the one the page holds in `change` (the clock moves in every one), and counts what rendered. */
async function tick(page: Page, change: Change, count = 5): Promise<Renders> {
  return page.evaluate(
    async ({ change: what, count: ticks }) => {
      interface Probe {
        dashboard(): Promise<Record<string, unknown>>;
        push(event: unknown): void;
      }
      const fixture = Reflect.get(window, 'ibFixture') as Probe;
      const state = Reflect.get(window, '__renders') as { recording: boolean; components: number; commits: number };
      const base = await fixture.dashboard();
      const settle = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 80));
      // Every dashboard is newer than the one before it, in this call and in the calls before (a late one is dropped).
      const after = Math.max((base.sampled_at_ms as number | null) ?? Date.now(), (Reflect.get(window, '__sent') as number | undefined) ?? 0);
      Reflect.set(window, '__sent', after + (ticks + 2) * 1000);
      const send = async (index: number, counted: boolean): Promise<void> => {
        const next = structuredClone(base) as { sampled_at_ms: number | null; gpu: Record<string, number> | null; host: Record<string, number> | null; models: { models: { display_name: string }[] } };
        next.sampled_at_ms = after + (index + 1) * 1000;
        if (counted && what === 'power' && next.gpu !== null) {
          next.gpu.gpu_utilization_pct = (next.gpu.gpu_utilization_pct ?? 0) + index + 1;
          next.gpu.power_draw_w = (next.gpu.power_draw_w ?? 0) + index + 1;
          next.gpu.temperature_c = (next.gpu.temperature_c ?? 0) + index + 1;
          next.gpu.graphics_clock_mhz = (next.gpu.graphics_clock_mhz ?? 0) + index + 1;
          next.gpu.energy_mj = (next.gpu.energy_mj ?? 0) + (index + 1) * 1000;
        }
        if (counted && what === 'live') {
          // keep in step with `liveTick`
          const move = (part: Record<string, number> | null, key: string, by: number): void => {
            if (part !== null) part[key] = (part[key] ?? 0) + by;
          };
          const document = next as unknown as { revision: number; status: { hibernation: Record<string, number> }; gpu: Record<string, unknown> | null };
          document.revision += (index + 1) * 4;
          move(document.status.hibernation, 'idle_ms', (index + 1) * 1005);
          if (document.gpu !== null) {
            const board = document.gpu as Record<string, number>;
            move(board, 'energy_mj', (index + 1) * 28_000);
            move(board, 'power_draw_w', (index % 3) - 1 + 0.25);
            move(board, 'graphics_clock_mhz', (index % 5) + 1);
            move(board, 'gpu_utilization_pct', index % 2);
            move(board, 'memory_utilization_pct', index % 2);
            document.gpu.cached = index % 2 === 0;
          }
          move(next.host, 'cpu_power_w', (index % 7) + 0.5);
          move(next.host, 'memory_used_mib', 40 + index);
        }
        if (counted && what === 'host') {
          if (next.host !== null) next.host.memory_used_mib = (next.host.memory_used_mib ?? 0) + (index + 1) * 64;
        }
        if (counted && what === 'memory') {
          if (next.gpu !== null) next.gpu.memory_used_mib = (next.gpu.memory_used_mib ?? 0) + (index + 1) * 64;
          if (next.host !== null) next.host.memory_used_mib = (next.host.memory_used_mib ?? 0) + (index + 1) * 64;
        }
        const row = next.models.models[0];
        if (counted && what === 'row' && row !== undefined) row.display_name = `Renamed ${String(index)}`;
        fixture.push({ kind: 'dashboard', dashboard: next });
        await settle();
      };
      // The first dashboard after the load carries the difference between the page's own and the fixture's: not counted.
      await settle();
      await send(0, false);
      state.components = 0;
      state.commits = 0;
      state.recording = true;
      for (let index = 1; index <= ticks; index += 1) await send(index, true);
      state.recording = false;
      return { components: state.components / ticks, commits: state.commits / ticks };
    },
    { change, count },
  );
}

/**
 * Waits until the page has stopped drawing: a screen reads what it shows one answer after another
 * (the model page its preview, then the prices of its options, its facts and its recipe), and an
 * answer that is drawn while a spec records is a render that no tick made. The page is quiet when
 * its commits have not grown for three looks in a row.
 */
async function quiet(page: Page): Promise<void> {
  const state = (): Promise<number> =>
    page.evaluate(() => {
      const renders = Reflect.get(window, '__renders') as { recording: boolean; components: number; commits: number };
      return renders.commits;
    });
  await page.evaluate(() => {
    const renders = Reflect.get(window, '__renders') as { recording: boolean; components: number; commits: number };
    renders.commits = 0;
    renders.recording = true;
  });
  let last = -1;
  let still = 0;
  await expect
    .poll(
      async () => {
        const commits = await state();
        still = commits === last ? still + 1 : 0;
        last = commits;
        return still;
      },
      { intervals: [100], timeout: 15_000 },
    )
    .toBeGreaterThanOrEqual(3);
  await page.evaluate(() => {
    const renders = Reflect.get(window, '__renders') as { recording: boolean; components: number; commits: number };
    renders.recording = false;
    renders.components = 0;
    renders.commits = 0;
  });
}

async function open(page: Page, scenario: string, route: string, mode: 'simple' | 'expert' = 'expert'): Promise<void> {
  await counting(page);
  await page.goto(`/?scenario=${scenario}&theme=dark&lang=en&mode=${mode}#${route}`);
  await ready(page);
  // the estimate of a model page says when it has answered
  if (route.startsWith('/models/')) await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await quiet(page);
}

/** What a screen that shows none of the board's figures may render for a tick of the GPU: the meter of the sidebar, and no more. */
const METER_ONLY = 60;

/**
 * What the model page may render for a poll of a live daemon: the meter of the sidebar (about 20
 * components) and the system memory bar of the estimate, which is the one figure of the page that
 * moves with the host's memory in use (2). The page itself (the head, the controls, the rows, the
 * recipe) renders none: it was 320 components on the Simple view and 790 on the Expert view.
 */
const METER_AND_MEMORY_BAR = 30;

test.describe('a dashboard tick renders only what reads what moved', () => {
  for (const [name, route] of [
    ['Models', '/models'],
    ['Engines', '/engines'],
    ['Roles', '/roles'],
    ['Energy', '/energy'],
    ['the model page', '/models/aster-35b-a3b'],
  ] as const) {
    test(`${name}: a tick that moves only the clock renders nothing`, async ({ page }) => {
      await open(page, 'ready', route);

      expect(await tick(page, 'clock')).toEqual({ components: 0, commits: 0 });
    });

    test(`${name}: a tick that moves the GPU's power, use and clocks renders nothing, no screen reads them`, async ({ page }) => {
      await open(page, 'ready', route);

      expect(await tick(page, 'power')).toEqual({ components: 0, commits: 0 });
    });

    test(`${name}: a poll of a live daemon renders the sidebar meter at most`, async ({ page }) => {
      await open(page, 'ready', route);

      const renders = await tick(page, 'live');

      expect(renders.components).toBeLessThanOrEqual(route.startsWith('/models/') ? METER_AND_MEMORY_BAR : METER_ONLY);
    });
  }

  test('Models with 150 rows: a tick of the clock, of a live daemon and of the GPU\'s memory renders no row', async ({ page }) => {
    await open(page, 'many-models', '/models');

    expect(await tick(page, 'clock')).toEqual({ components: 0, commits: 0 });
    expect(await tick(page, 'power')).toEqual({ components: 0, commits: 0 });
    expect((await tick(page, 'live')).components).toBeLessThanOrEqual(METER_ONLY);
    expect((await tick(page, 'memory')).components).toBeLessThanOrEqual(METER_ONLY);
  });

  for (const mode of ['simple', 'expert'] as const) {
    test(`the model page, ${mode} view: a poll of a live daemon renders the sidebar meter and the system memory bar, and nothing else`, async ({ page }) => {
      await open(page, 'ready', '/models/aster-35b-a3b', mode);

      const renders = await tick(page, 'live');

      // What the page does not draw for a poll is its own: 2 components for the bar, about 20 for the meter.
      expect(renders.components).toBeGreaterThan(0);
      expect(renders.components).toBeLessThanOrEqual(METER_AND_MEMORY_BAR);
    });

    test(`the model page, ${mode} view: the host's memory in use moves the system memory bar, and the page does not render for it`, async ({ page }) => {
      await open(page, 'ready', '/models/aster-35b-a3b', mode);
      const rail = page.locator('[aria-labelledby="md-rail-title"]');
      const before = await rail.innerText();

      const renders = await tick(page, 'host');

      // The bar follows the host: 64 MiB more with every tick, five ticks, nearly a GB.
      expect(await rail.innerText()).not.toBe(before);
      expect(renders.components).toBeLessThanOrEqual(METER_AND_MEMORY_BAR);
    });
  }

  test('the model page does not render for the power of the GPU, and renders for the card\'s own memory', async ({ page }) => {
    await open(page, 'ready', '/models/aster-35b-a3b');

    expect((await tick(page, 'power')).components).toBe(0);
    expect((await tick(page, 'memory')).components).toBeGreaterThan(METER_ONLY);
  });

  test('a row that changes is drawn as it changed, and the rows that did not are drawn as they were', async ({ page }) => {
    // The scenario of nine models: all of them are on screen (the long list draws the ones below the fold lazily).
    await open(page, 'ready', '/models');
    const lines = async (): Promise<string[]> => (await page.locator('main').innerText()).split('\n').filter((line) => line.trim() !== '');
    const before = await lines();

    const renders = await tick(page, 'row', 3);

    expect(renders.components).toBeGreaterThan(0);
    const after = await lines();
    expect(after.some((line) => line.includes('Renamed 3'))).toBe(true);
    // what the screen said of the other rows, it says now: the same lines, the renamed row's own apart
    expect(after).toHaveLength(before.length);
    expect(before.filter((line) => !after.includes(line)).length).toBeLessThanOrEqual(8);
  });

  test('the start page shows the live figures, so it renders for every tick', async ({ page }) => {
    await open(page, 'ready', '/');

    expect((await tick(page, 'clock')).components).toBeGreaterThan(0);
  });
});
