import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, ready } from './helpers.ts';

// What one step of the memory slider costs the model page, counted in components that render (a count
// is exact; a time is a flake, and `slider-step.mjs` measures the time). A step stages a memory: the
// slider, the figures under it and the bar show it, and nothing else of the page does, so the Expert
// rows, the head, the engine and the rail are not drawn for it (`settled.ts`). The preview of the
// staged memory is asked for when the thumb has rested (a drag) or the key is let go, not for every
// step, and the figures that wait for it say so (`aria-busy`, a disabled Apply). React calls the
// DevTools hook on every commit, in a production build too; the fibers that did work in a commit are
// counted from it, one number per commit.

const MODEL = 'aster-35b-a3b';

/** The hook, installed before the page's scripts run: the components that rendered in each commit while it records. */
async function counting(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const state = { recording: false, commits: [] as number[] };
    Reflect.set(window, '__steps', state);
    // function component, forward ref, memo, simple memo
    const COMPONENT_TAGS = [0, 11, 14, 15];
    interface Fiber {
      readonly tag: number;
      readonly flags: number;
      readonly child: Fiber | null;
      readonly sibling: Fiber | null;
      readonly alternate: Fiber | null;
    }
    const visit = (first: Fiber | null): number => {
      let count = 0;
      for (let fiber = first; fiber !== null; fiber = fiber.sibling) {
        const before = fiber.alternate;
        const rendered = before === null || (fiber.flags & 1) === 1;
        if (rendered && COMPONENT_TAGS.includes(fiber.tag)) count += 1;
        // A subtree that kept its child was bailed out of whole: nothing in it rendered.
        if (fiber.child !== before?.child) count += visit(fiber.child);
      }
      return count;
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
        if (state.recording) state.commits.push(visit(root.current.child));
      },
    });
  });
}

async function open(page: Page, query: string, mode: 'simple' | 'expert'): Promise<void> {
  await counting(page);
  await page.goto(`/?${query}&lang=en&theme=dark&mode=${mode}#/models/${MODEL}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await rested(page);
  await drawnNoMore(page);
}

/**
 * Waits until the page has stopped drawing (the prices of its options come after the estimate): the
 * commits it makes while this looks are not counted by what follows, which starts from none.
 */
async function drawnNoMore(page: Page): Promise<void> {
  const reset = (recording: boolean): Promise<void> =>
    page.evaluate((record) => {
      const state = Reflect.get(window, '__steps') as { recording: boolean; commits: number[] };
      state.commits = [];
      state.recording = record;
    }, recording);
  await reset(true);
  let last = -1;
  let still = 0;
  await expect
    .poll(
      async () => {
        const commits = await page.evaluate(() => (Reflect.get(window, '__steps') as { commits: number[] }).commits.length);
        still = commits === last ? still + 1 : 0;
        last = commits;
        return still;
      },
      { intervals: [100], timeout: 15_000 },
    )
    .toBeGreaterThanOrEqual(3);
  await reset(false);
}

const rail = (page: Page): Locator => page.locator('[aria-labelledby="md-rail-title"]');
const slider = (page: Page): Locator => page.locator('#md-context').getByRole('slider');
const applyButton = (page: Page): Locator => page.locator('#md-bar').getByRole('button').last();

/** A wait until the preview behind the rail has answered. */
async function rested(page: Page): Promise<void> {
  await expect(rail(page)).toHaveAttribute('aria-busy', 'false');
}

interface Burst {
  /** The components that rendered in each commit of the burst, in order. */
  readonly commits: readonly number[];
  /** The previews and cost reads the page asked for during the burst. */
  readonly asked: number;
  /** What the page said when the last key was done, before anything had time to rest. */
  readonly busy: string | null;
  readonly applyDisabled: boolean;
  readonly valueText: string | null;
  readonly memoryText: string;
  /** Whether the rail still offers "Memory to …", the way out of a card that is too small. */
  readonly offersMemoryFix: boolean;
}

/**
 * Presses `key` `times` times with nothing but microtasks in between, so that no timer of the page
 * can run (a key that is held down repeats faster than the rest of the debounce), and reads what the
 * page shows when the last one is done.
 */
async function burst(page: Page, key: string, times: number): Promise<Burst> {
  await slider(page).focus();
  return page.evaluate(
    async ({ which, count }) => {
      interface Probe {
        calls: string[];
      }
      const fixture = Reflect.get(window, 'ibFixture') as Probe;
      const state = Reflect.get(window, '__steps') as { recording: boolean; commits: number[] };
      const before = fixture.calls.filter((call) => call.startsWith('preview') || call.startsWith('costs')).length;
      state.commits = [];
      state.recording = true;
      const target = document.activeElement;
      // React draws a key's change in a microtask: waiting for microtasks only lets it, and no timer of the page, run.
      const drawn = async (): Promise<void> => {
        await Promise.resolve();
        await Promise.resolve();
      };
      for (let index = 0; index < count; index += 1) {
        target?.dispatchEvent(new KeyboardEvent('keydown', { key: which, bubbles: true, cancelable: true }));
        await drawn();
      }
      state.recording = false;
      const bar = document.querySelector('#md-bar');
      const apply = bar === null ? [] : [...bar.querySelectorAll('button')];
      return {
        commits: [...state.commits],
        asked: fixture.calls.filter((call) => call.startsWith('preview') || call.startsWith('costs')).length - before,
        busy: document.querySelector('[aria-labelledby="md-rail-title"]')?.getAttribute('aria-busy') ?? null,
        applyDisabled: apply.at(-1)?.hasAttribute('disabled') ?? false,
        valueText: document.querySelector('#md-context [role="slider"]')?.getAttribute('aria-valuetext') ?? null,
        memoryText: document.querySelector('#md-context')?.textContent ?? '',
        offersMemoryFix: [...document.querySelectorAll('button')].some((button) => button.textContent.trim().startsWith('Memory to ')),
      };
    },
    { which: key, count: times },
  );
}

/**
 * A step may draw this many components at most: the slider, its figures, the presets that name the
 * memory, the recipe's line (its table is drawn once, `RecipeBlock`), the bar. 150 on the Simple view,
 * 180 on the Expert view; it was 180 and 210 while the recipe's table was drawn for every step.
 */
const STEP_LIMIT = { simple: 160, expert: 190 } as const;

/**
 * The answer of the estimate may draw this many: the sections that show its figures (the slider's
 * figures, the presets, the rail, the head's start, the bar, and on the Expert view the memory's row,
 * the slots, the raw arguments and the command), not the page. 205 on the Simple view, 245 on the Expert
 * view; the whole page is 300 and 770.
 */
const ANSWER_LIMIT = { simple: 260, expert: 300 } as const;

/**
 * The prices of the options, which come in another answer, may draw this many: the preset cards, and
 * on the Expert view the three rows that carry a price (placement, cache, look-ahead). 150 on the
 * Simple view, 380 on the Expert view.
 */
const PRICES_LIMIT = { simple: 190, expert: 440 } as const;

/** The rows the page is drawn for: llama.cpp with an extension on offer, Strata with one, and Edge0. */
const ROWS = [
  { id: 'llama.cpp', query: 'scenario=ready&reach=offered' },
  { id: 'Strata', query: 'scenario=ready&engine=strata-bare&reach=offered&gpu=64' },
  { id: 'Edge0', query: 'scenario=ready&engine=edge0&reach=unlisted' },
] as const;

for (const mode of ['simple', 'expert'] as const) {
  for (const row of ROWS) {
    test(`${row.id}, ${mode} view: a step of the memory slider draws the slider and what shows the memory, not the page`, async ({ page }) => {
      await open(page, row.query, mode);

      const stepped = await burst(page, 'ArrowLeft', 4);

      // One commit a step. The first stages a change on a page that had none (the head and the rail learn of it); the steps after it draw what shows the memory.
      expect(stepped.commits).toHaveLength(4);
      for (const drawn of stepped.commits.slice(1)) {
        expect(drawn).toBeGreaterThan(0);
        expect(drawn).toBeLessThanOrEqual(STEP_LIMIT[mode]);
      }
      // The memory staged is on the slider at once; the preview of it is still to come, and the page says so.
      await expect(slider(page)).toHaveAttribute('aria-valuetext', stepped.valueText ?? '');
      expect(stepped.busy).toBe('true');
      expect(stepped.applyDisabled).toBe(true);
    });
  }

  test(`${mode} view: the preview of the memory is drawn once, when it has come, and the page then judges it`, async ({ page }) => {
    await open(page, 'scenario=ready&reach=offered', mode);
    // The prices of the options are another answer of the library: held back here, so that the commit of the estimate is counted alone.
    await page.evaluate(() => {
      const fixture = Reflect.get(window, 'ibFixture') as { costs: { costs: (...request: unknown[]) => Promise<unknown> } };
      const original = fixture.costs.costs.bind(fixture.costs);
      const held: (() => void)[] = [];
      Reflect.set(window, '__heldPrices', held);
      fixture.costs.costs = async (...request: unknown[]) => {
        const answer = await original(...request);
        return new Promise((resolve) => {
          held.push(() => {
            resolve(answer);
          });
        });
      };
    });
    const stepped = await burst(page, 'ArrowLeft', 4);
    const step = Math.max(...stepped.commits.slice(1));

    const record = async (): Promise<readonly number[]> =>
      page.evaluate(() => {
        const state = Reflect.get(window, '__steps') as { recording: boolean; commits: number[] };
        state.recording = false;
        return [...state.commits];
      });
    await page.evaluate(() => {
      const state = Reflect.get(window, '__steps') as { recording: boolean; commits: number[] };
      state.commits = [];
      state.recording = true;
    });
    await rested(page);
    const arrived = await record();

    // The answer is what draws the rail, the figures it moves and the bar, and not the page.
    expect(Math.max(...arrived)).toBeGreaterThan(step);
    expect(Math.max(...arrived)).toBeLessThanOrEqual(ANSWER_LIMIT[mode]);
    await expect(applyButton(page)).toBeEnabled();

    // The prices come after it and draw the rows that carry them.
    await expect.poll(() => page.evaluate(() => (Reflect.get(window, '__heldPrices') as unknown[]).length)).toBeGreaterThan(0);
    await page.evaluate(() => {
      const state = Reflect.get(window, '__steps') as { recording: boolean; commits: number[] };
      state.commits = [];
      state.recording = true;
      for (const release of Reflect.get(window, '__heldPrices') as (() => void)[]) release();
    });
    // the prices are drawn when they have come: at least one commit, and no new one between two looks
    let looked = -1;
    await expect
      .poll(
        async () => {
          const commits = await page.evaluate(() => (Reflect.get(window, '__steps') as { commits: number[] }).commits.length);
          const still = commits > 0 && commits === looked;
          looked = commits;
          return still;
        },
        { intervals: [100] },
      )
      .toBe(true);
    const priced = await record();
    expect(priced.length).toBeGreaterThan(0);
    expect(Math.max(...priced)).toBeLessThanOrEqual(PRICES_LIMIT[mode]);
  });
}

test('a key held down asks no preview of its own at any step: the rest of the debounce asks one', async ({ page }) => {
  await open(page, 'scenario=ready&reach=offered', 'simple');
  const before = (await calls(page)).filter((call) => call.startsWith('preview')).length;

  const stepped = await burst(page, 'ArrowLeft', 8);

  expect(stepped.asked).toBe(0);
  await rested(page);
  const after = (await calls(page)).filter((call) => call.startsWith('preview')).length - before;
  // One look for the staged memory, and none for the steps on the way.
  expect(after).toBeGreaterThanOrEqual(1);
  expect(after).toBeLessThanOrEqual(2);
  await expect(applyButton(page)).toBeEnabled();
});

test('a card that is too small: stepping through it searches for the memory that fits only when the memory has rested', async ({ page }) => {
  await open(page, 'scenario=resident&gpu=24', 'simple');
  // The memory at the top, and the thinking off, is more than the card holds: the page offers the memory that fits.
  await slider(page).focus();
  await page.keyboard.press('End');
  await page.locator('#md-thinking').getByRole('radio', { name: 'Off' }).click();
  await rested(page);
  await expect(page.getByRole('button', { name: /^Memory to / })).toBeVisible();

  const stepped = await burst(page, 'ArrowLeft', 2);

  // The search asks one preview per stop; it did not start for a step. The way out it found is for the memory that was, and is gone with the first step.
  expect(stepped.asked).toBe(0);
  expect(stepped.offersMemoryFix).toBe(false);
  await rested(page);
  await expect(page.getByRole('button', { name: /^Memory to / })).toBeVisible();
});

test('a step into the extended zone says at once that the memory is extended, and the preview then confirms it', async ({ page }) => {
  await open(page, 'scenario=ready&reach=offered&gpu=64', 'simple');
  await slider(page).focus();

  const stepped = await burst(page, 'End', 1);

  // The slider, its label and the sentence under it follow the key; they do not wait for the preview.
  expect(stepped.valueText).toBe('1M tokens, extended');
  expect(stepped.memoryText).toContain('Its makers describe this extension (YaRN ×4).');
  expect(stepped.memoryText).toContain('Past the 256K this model was trained for.');
  await rested(page);
  await expect(page.locator('#md-context').getByText('Extended', { exact: true })).toBeVisible();
  await expect(applyButton(page)).toBeEnabled();

  // Back to a stop the model was trained for: the words go with it.
  const back = await burst(page, 'Home', 1);
  expect(back.valueText).toBe('4K tokens');
  expect(back.memoryText).not.toContain('YaRN');
  await rested(page);
  await expect(page.locator('#md-context').getByText('Extended', { exact: true })).toHaveCount(0);
});
