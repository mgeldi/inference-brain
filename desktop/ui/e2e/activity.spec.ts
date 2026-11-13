import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, playScenario, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Activity screen against the fixture build. The structure is asserted (what each card says in
// each state, the gaps a lease leaves, the cost that is labelled an estimate, the endpoint without
// telemetry, the filters, the live tail and its cap, the pause of the charts); the pictures go to
// target/desktop-shots/activity/ (`activity-<scenario>-<theme>-<lang>.png`) for the visual protocol:
//   ready  the daemon of today: the hour of the current launch, no persisted day
//   day    a daemon that keeps a day (?history=day), the 24 h range chosen: the state of the mockup
//   lease  the same with the GPU lent (?scenario=lease&history=day)
// each at 1440 x 900; `-small` is 800 x 520, `-full` a tall window that shows the whole page, `-zoom200`
// a 720 x 450 window at 2x and `xx` the pseudo-locale.

type Theme = (typeof THEMES)[number];
type Lang = (typeof LANGS)[number];

/** Opens the Activity page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string, theme: Theme = 'dark', lang: Lang = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}&lang=${lang}#/activity`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(card(page, 'speed')).toBeVisible();
}

/** A card of the page, by the id of its heading. */
const card = (page: Page, name: string): Locator => page.locator(`section[aria-labelledby="activity-${name}"]`);
const CARDS = ['speed', 'energy', 'requests', 'leases', 'events', 'gateway', 'log'] as const;

const range = (page: Page, id: 'm5' | 'h1' | 'd1'): Locator => page.locator(`[role="radiogroup"] button[role="radio"][value="${id}"]`);

/** Chooses the 24 h range of a daemon that keeps a day. */
async function chooseDay(page: Page): Promise<void> {
  await range(page, 'd1').click();
  await expect(range(page, 'd1')).toBeChecked();
  await settled(page);
}

/** What the page has that sticks out of the card it is in: the names of the elements. */
function stuckOut(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const found: string[] = [];
    for (const section of document.querySelectorAll('main section')) {
      const edge = section.getBoundingClientRect().right;
      for (const child of section.querySelectorAll('*')) {
        const box = child.getBoundingClientRect();
        if (box.width > 0 && box.right > edge + 1) found.push(`${child.tagName} ${child.textContent.slice(0, 24)}`);
      }
    }
    return found;
  });
}

test.describe('the page in the window', () => {
  for (const theme of THEMES) {
    for (const lang of LANGS) {
      test(`ready in ${theme} and ${lang}: every card, no overflow, clean`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await open(page, 'scenario=ready', theme, lang);
        for (const name of CARDS) await expect(card(page, name), name).toBeVisible();

        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        expect(await stuckOut(page)).toEqual([]);
        await settled(page);
        await page.screenshot({ path: shotPath('activity', 'activity', `ready-${theme}-${lang}`) });

        await page.setViewportSize({ width: 800, height: 520 });
        await settled(page);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await stuckOut(page)).toEqual([]);
        await page.screenshot({ path: shotPath('activity', 'activity', `ready-${theme}-${lang}-small`) });
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });

      test(`the day in ${theme} and ${lang}: 24 h chosen, gaps labelled, no overflow, clean`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await open(page, 'scenario=ready&history=day', theme, lang);
        await chooseDay(page);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        expect(await stuckOut(page)).toEqual([]);
        await page.screenshot({ path: shotPath('activity', 'activity', `day-${theme}-${lang}`) });

        // The whole page, in a window tall enough to hold it.
        await page.setViewportSize({ width: 1440, height: 1700 });
        await settled(page);
        await page.screenshot({ path: shotPath('activity', 'activity', `day-full-${theme}-${lang}`) });
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });

      test(`the lent GPU in ${theme} and ${lang}: the lease is active, its gap runs on to now, clean`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await open(page, 'scenario=lease&history=day', theme, lang);
        await chooseDay(page);
        await expect(card(page, 'leases').locator('[data-lease-active]')).toHaveCount(1);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        expect(await stuckOut(page)).toEqual([]);
        await page.screenshot({ path: shotPath('activity', 'activity', `lease-${theme}-${lang}`) });
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }

  test('the states without a day, a log or a price are clean in both themes, and the page at 200 % zoom does not overflow', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    for (const theme of THEMES) {
      for (const query of ['scenario=notel', 'scenario=empty', 'scenario=sleeping', 'scenario=ready&activity=off', 'scenario=stopped-by-user&price=none&logs=off']) {
        await open(page, query, theme);
        expect(await overflow(page), query).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page), `${query} ${theme}`).toEqual([]);
        expect(await stuckOut(page), query).toEqual([]);
        await settled(page);
        await page.screenshot({ path: shotPath('activity', 'activity', `${query.replace(/[=&]/g, '-')}-${theme}-en`) });
      }
    }
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('nothing sticks out of its card in German and in the pseudo-locale, wide and small', async ({ page }) => {
    for (const lang of ['de', 'xx'] as const) {
      for (const query of ['scenario=ready&history=day', 'scenario=notel', 'scenario=lease&history=day', 'scenario=empty&activity=off']) {
        for (const size of [{ width: 1440, height: 900 }, { width: 800, height: 520 }]) {
          await page.setViewportSize(size);
          await open(page, query, 'dark', lang);
          expect(await stuckOut(page), `${query} ${lang} ${String(size.width)}`).toEqual([]);
          expect(await overflow(page), `${query} ${lang} ${String(size.width)}`).toBeLessThanOrEqual(0);
        }
      }
    }
  });
});

test.describe('a 720 x 450 window at 2x (a 1440 x 900 window at 200 % zoom)', () => {
  test.use({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2 });

  test('does not overflow and stays readable', async ({ page }) => {
    await open(page, 'scenario=ready&history=day');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await stuckOut(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('activity', 'activity', 'ready-dark-en-zoom200') });
  });
});

test.describe('the ranges', () => {
  test('a daemon that keeps an energy ledger offers 24 h, a daemon without a ledger or a day does not, and one that keeps a day offers it', async ({ page }) => {
    await open(page, 'scenario=ready');
    await expect(range(page, 'h1')).toBeChecked();
    await expect(range(page, 'm5')).toBeVisible();
    await expect(range(page, 'd1')).toBeVisible();
    await expect(page.getByText(/^Last 1 h:/)).toBeVisible();

    await open(page, 'scenario=ready&energy=off');
    await expect(range(page, 'd1')).toHaveCount(0);

    await open(page, 'scenario=ready&history=day&energy=off');
    await expect(range(page, 'd1')).toBeVisible();
    await chooseDay(page);
    await expect(page.getByText(/^Last 24 h:/)).toBeVisible();
    await expect(card(page, 'speed').getByText('24 h ago')).toBeVisible();
  });

  test('over the ledger the 24 h range is the energy\'s, and the speed card says it keeps the last hour', async ({ page }) => {
    await open(page, 'scenario=ready');
    await chooseDay(page);

    await expect(card(page, 'energy').getByText('in the last 24 h')).toBeVisible();
    await expect(card(page, 'energy').getByText('24 h ago')).toBeVisible();
    // AA6: the speed card is no longer bound to the hour of samples — over the day it draws the
    // daemon's per-request history, one dot per request, and states the prompt speed of the new
    // tokens beside the decode figure. The sentence "Answer speed is kept for the last hour" is
    // gone, because the requests a speed figure reads are kept past the hour.
    await expect(card(page, 'speed')).toContainText('One point per request');
    await expect(card(page, 'speed')).toContainText(/Typically [\d,.]+ new tokens per request \(median\)/);
    await expect(card(page, 'speed')).not.toContainText('Answer speed is kept for the last hour.');
  });

  test('a model that is not serving has 5 min and, with a persisted day or an energy ledger, 24 h; the empty chart says why', async ({ page }) => {
    await open(page, 'scenario=sleeping&energy=off');
    await expect(range(page, 'h1')).toHaveCount(0);
    await expect(range(page, 'd1')).toHaveCount(0);
    await expect(card(page, 'speed')).toContainText('Paused while the model sleeps');

    await open(page, 'scenario=lease&history=day&energy=off');
    await expect(range(page, 'm5')).toBeChecked();
    await expect(range(page, 'd1')).toBeVisible();
    await expect(card(page, 'speed')).toContainText('Paused while the GPU is lent');
  });

  test('the energy ledger keeps recording while the model sleeps or the GPU is lent, so the hour and the day are offered over it', async ({ page }) => {
    await open(page, 'scenario=sleeping');
    await expect(range(page, 'h1')).toBeVisible();
    await expect(range(page, 'd1')).toBeVisible();
    await expect(card(page, 'speed')).toContainText('Paused while the model sleeps');
    await expect(card(page, 'energy').locator('[data-cost]')).toBeVisible();
  });

  test('the range control is a radio group the arrow keys move', async ({ page }) => {
    await open(page, 'scenario=ready&history=day');
    await range(page, 'h1').focus();
    // A key held for a moment, like a person's: Radix chooses the item that arrow focus lands on.
    await page.keyboard.press('ArrowRight', { delay: 60 });
    await expect(range(page, 'd1')).toBeChecked();
    await expect(card(page, 'speed').getByText('24 h ago')).toBeVisible();
  });
});

test.describe('charts_pause_when_the_window_is_hidden_and_resume_without_animating_the_gap', () => {
  test('a hidden window reads nothing, comes back with one read and no animation on the charts', async ({ page }) => {
    await page.clock.install();
    // The reads are counted from the moment the fixture API exists, before the page binds them.
    await page.addInitScript(() => {
      type Counted = Record<string, (...args: unknown[]) => unknown>;
      const counter: Record<string, number> = { history: 0, log: 0, counters: 0, energy: 0 };
      Reflect.set(window, 'reads', counter);
      const count = (owner: Counted, name: string, key: string): void => {
        const original = owner[name];
        if (original === undefined) return;
        owner[name] = (...args: unknown[]) => {
          counter[key] = (counter[key] ?? 0) + 1;
          return original.apply(owner, args);
        };
      };
      let api: unknown = undefined;
      Object.defineProperty(window, 'ibFixture', {
        configurable: true,
        get: () => api,
        set: (value: Counted & { activity: Counted; energy: Counted }) => {
          count(value, 'telemetryHistory', 'history');
          count(value.activity, 'logTail', 'log');
          count(value.activity, 'counters', 'counters');
          count(value.energy, 'history', 'energy');
          api = value;
        },
      });
    });
    await open(page, 'scenario=ready');
    const reads = (key: 'history' | 'log' | 'counters' | 'energy'): Promise<number> =>
      page.evaluate((name) => (Reflect.get(window, 'reads') as Record<string, number>)[name] ?? 0, key);
    // The page's first reads are made when it mounts; the count starts once they are in, so that a
    // first read that comes late on a loaded machine is not counted as one of the timers'.
    for (const key of ['history', 'log', 'counters'] as const) await expect.poll(() => reads(key)).toBeGreaterThan(0);
    await page.evaluate(() => {
      const counter = Reflect.get(window, 'reads') as Record<string, number>;
      for (const key of Object.keys(counter)) counter[key] = 0;
    });

    // The speed history every 5 s, the live log every 2 s, the counters every 5 s, the energy of the hour every 30 s.
    await page.clock.runFor(11_000);
    expect([await reads('history'), await reads('log'), await reads('counters'), await reads('energy')]).toEqual([2, 5, 2, 0]);

    await page.evaluate(() => {
      document.documentElement.setAttribute('data-window', 'hidden');
    });
    await page.clock.runFor(60_000);
    expect([await reads('history'), await reads('log'), await reads('counters'), await reads('energy')], 'a hidden window makes no request').toEqual([2, 5, 2, 0]);

    await page.evaluate(() => {
      document.documentElement.removeAttribute('data-window');
    });
    // One read on the return catches every chart and the log up from data; nothing replays the minute that passed.
    await expect.poll(() => reads('history')).toBe(3);
    expect([await reads('log'), await reads('counters'), await reads('energy')]).toEqual([6, 3, 1]);
    await page.clock.runFor(5_000);
    expect([await reads('history'), await reads('counters')]).toEqual([4, 4]);

    const moving = await card(page, 'speed')
      .locator('svg')
      .first()
      .evaluate((svg) => document.getAnimations().filter((animation) => animation.effect instanceof KeyframeEffect && svg.contains(animation.effect.target)).length);
    expect(moving, 'the chart does not animate').toBe(0);
  });
});

test.describe('lease_gap_is_drawn_and_labelled', () => {
  test('the speed line breaks where the card was lent and each break has a note with the holder and the time', async ({ page }) => {
    await open(page, 'scenario=ready&history=day');
    await chooseDay(page);
    const notes = card(page, 'speed').locator('[data-gap]');
    expect(await notes.count()).toBeGreaterThanOrEqual(2);
    await expect(notes.first()).toContainText(/Gap .*GPU lent to (ComfyUI|Blender)/);
    await expect(notes.filter({ hasText: /\d{2}:\d{2}–\d{2}:\d{2}/ }).first()).toBeVisible();
  });

  test('a lease that lasts is a speed gap that runs on to now, named in the note', async ({ page }) => {
    await open(page, 'scenario=lease&history=day');
    await chooseDay(page);
    await expect(card(page, 'speed').locator('[data-gap]').filter({ hasText: /^Gap since .*render-job/ })).toHaveCount(1);
  });

  test('the energy card has no lease gap: the ledger records while the card is lent, and a gap in its line means nothing was measured', async ({ page }) => {
    await open(page, 'scenario=lease&history=day');
    await chooseDay(page);
    await expect(card(page, 'energy').locator('[data-gap]')).toHaveCount(0);
    await expect(card(page, 'energy')).not.toContainText('GPU lent to');
    await expect(card(page, 'energy').locator('[data-cost]')).toBeVisible();
  });

  test('without a persisted day the hour has no lease gap to label', async ({ page }) => {
    await open(page, 'scenario=ready');
    await expect(card(page, 'speed').locator('[data-gap]')).toHaveCount(0);
  });
});

test.describe('energy_cost_is_labelled_an_estimate', () => {
  test('the card opens on Total: the cost first as an estimate, the energy and its split, mean and peak power, and what is not measured', async ({ page }) => {
    await open(page, 'scenario=ready');
    const energy = card(page, 'energy');

    await expect(energy.getByRole('radio', { name: 'Total' })).toBeChecked();
    await expect(energy.locator('[data-cost]')).toContainText(/^€\d+\.\d{2,3}$/);
    await expect(energy.getByText('Estimate', { exact: true })).toBeVisible();
    await expect(energy.getByText('in the last 1 h')).toBeVisible();
    await expect(energy.locator('[data-kwh]')).toContainText(/\d[.,]\d+\s*kWh/);
    await expect(energy).toContainText(/CPU \d[.,]\d+\s*kWh · GPU \d[.,]\d+\s*kWh/);
    await expect(energy.getByText(/^Mean/)).toBeVisible();
    await expect(energy.getByText(/^Peak/)).toBeVisible();
    await expect(energy.getByText('Watts, CPU and GPU together, as their sensors report them')).toBeVisible();
    await expect(energy.getByText('All programs count. Memory, disks, fans and the power supply are not measured.')).toBeVisible();
    await expect(energy.getByRole('button', { name: 'Cost history' })).toBeVisible();
  });

  test('the part switch shows the CPU or the GPU alone: its cost, its watts and its legend', async ({ page }) => {
    await open(page, 'scenario=ready');
    const energy = card(page, 'energy');
    const total = await energy.locator('[data-cost]').innerText();

    await energy.getByRole('radio', { name: 'CPU' }).click();
    await expect(energy.getByText('CPU, in the last 1 h')).toBeVisible();
    await expect(energy.getByText('Watts, CPU, as its sensor reports it')).toBeVisible();
    await expect(energy.locator('[data-cost]')).not.toHaveText(total);
    await energy.getByRole('radio', { name: 'GPU' }).click();
    await expect(energy.getByText('GPU, in the last 1 h')).toBeVisible();
    await expect(energy.getByText('Watts, GPU, as the driver reports it')).toBeVisible();
    await energy.getByRole('radio', { name: 'Total' }).click();
    await expect(energy.locator('[data-cost]')).toHaveText(total);
  });

  test('a PC that does not report the CPU: the segment is disabled with a tooltip, and the total is the GPU alone, said in words', async ({ page }) => {
    await open(page, 'scenario=ready&energy=nocpu');
    const energy = card(page, 'energy');

    await expect(energy.getByRole('radio', { name: 'CPU' })).toBeDisabled();
    await expect(energy.getByRole('radio', { name: 'GPU' })).toBeEnabled();
    await expect(energy).toContainText('GPU only');
    await expect(energy).toContainText("This PC does not report the CPU's power, so the total is the GPU alone.");
    await energy.getByRole('radio', { name: 'CPU' }).hover({ force: true });
    await expect(page.getByRole('tooltip').filter({ hasText: 'Not reported on this PC' })).toBeVisible();
  });

  test('a PC that reports neither says so, keeps its frame and draws no number', async ({ page }) => {
    await open(page, 'scenario=ready&energy=none');
    const energy = card(page, 'energy');

    await expect(energy).toContainText('This PC reports no power for the CPU or the GPU.');
    await expect(energy.locator('[data-cost]')).toHaveCount(0);
    await expect(energy.getByRole('radio', { name: 'CPU' })).toBeDisabled();
    await expect(energy.getByRole('radio', { name: 'GPU' })).toBeDisabled();
    await expect(energy).toContainText('Nothing has been measured for this range yet');
  });

  test('a GPU known from power readings says so, and hours the service did not run are named gaps, not zeros', async ({ page }) => {
    await open(page, 'scenario=ready&energy=power');
    await expect(card(page, 'energy')).toContainText('GPU energy is worked out from power readings.');

    // at noon, so that the three hours of the night the service did not run lie inside the 24 hours
    await page.clock.setFixedTime(new Date(2026, 10, 2, 12, 0));
    await open(page, 'scenario=ready&energy=gaps');
    await chooseDay(page);
    const energy = card(page, 'energy');
    await expect(energy).toContainText('Gaps: nothing was measured');
    await expect(energy).toContainText(/Measured \d+\s+h/);
  });

  test('the cost has three decimals while it is below a cent: five minutes cost tenths of a cent', async ({ page }) => {
    await open(page, 'scenario=ready');
    await range(page, 'm5').click();
    await expect(card(page, 'energy').locator('[data-cost]')).toContainText(/^(€0\.00\d|<\s€0\.001)$/);
  });

  test('the price is editable: a good price is kept and moves the cost, a bad one is refused in words', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const energy = card(page, 'energy');
    const before = await energy.locator('[data-cost]').innerText();
    await energy.getByRole('button', { name: 'Change' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await expect(dialog).toBeVisible();

    await dialog.getByRole('textbox', { name: 'Price' }).fill('abc');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog.getByText('Enter a price such as 0.32 or 0,32.')).toBeVisible();
    await expect(dialog).toBeVisible();

    await dialog.getByRole('textbox', { name: 'Price' }).fill('0,64');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);
    await expect(energy.locator('[data-price]')).toContainText('0.64');
    // from now on: the hour that has passed keeps the price it had
    await expect(energy.locator('[data-cost]')).toHaveText(before);
    await expect(energy.getByRole('button', { name: 'Change' })).toBeFocused();
  });

  test('a price for the whole history prices the hour that has passed, and the cost moves', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const energy = card(page, 'energy');
    const before = await energy.locator('[data-cost]').innerText();
    await energy.getByRole('button', { name: 'Change' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await dialog.getByRole('radio', { name: 'For the whole history' }).click();
    await dialog.getByRole('textbox', { name: 'Price' }).fill('0,64');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);

    await expect(energy.locator('[data-cost]')).not.toHaveText(before);
    expect(Number((await energy.locator('[data-cost]').innerText()).replace(/[^\d.]/g, ''))).toBeGreaterThan(Number(before.replace(/[^\d.]/g, '')) * 1.5);
  });

  test('without a price the hero is the energy, with one quiet sentence and an offer to set one', async ({ page }) => {
    await open(page, 'scenario=ready&price=none');
    const energy = card(page, 'energy');

    await expect(energy.locator('[data-cost]')).toHaveCount(0);
    await expect(energy.getByText('Estimate', { exact: true })).toHaveCount(0);
    await expect(energy.locator('[data-kwh]')).toContainText('kWh');
    await expect(energy.getByText('Set an electricity price to see the cost.')).toBeVisible();
    await expect(energy.getByRole('button', { name: 'Set price' })).toBeVisible();
  });

  test('the energy is the ledger\'s, so a daemon with none of the extra Activity reads still shows it, and one without a ledger says so', async ({ page }) => {
    await open(page, 'scenario=ready&activity=off');
    await expect(card(page, 'energy').locator('[data-cost]')).toBeVisible();
    await expect(card(page, 'energy').getByRole('button', { name: 'Change' })).toBeVisible();

    await open(page, 'scenario=ready&energy=off');
    await expect(card(page, 'energy')).toContainText('This background service keeps no energy history yet.');
    await expect(card(page, 'energy').locator('[data-cost]')).toHaveCount(0);
  });

  test('a daemon older than the ledger says so, offers no price to set and no part to pick, and does not wait for ever', async ({ page }) => {
    await open(page, 'scenario=ready&energy=off');
    const energy = card(page, 'energy');

    await expect(energy.locator('[data-unavailable]')).toHaveText('This background service keeps no energy history yet.');
    await expect(energy.getByRole('button')).toHaveCount(0);
    await expect(energy.getByRole('radio')).toHaveCount(0);
    await expect(energy.locator('.animate-pulse')).toHaveCount(0);
    await expect(energy.locator('[data-failed]')).toHaveCount(0);
    // the 24 h range is not offered over a ledger that is not there
    await expect(range(page, 'd1')).toHaveCount(0);
  });

  test('a read that fails is an error with a way to try again, never the words of a daemon without a ledger', async ({ page }) => {
    await open(page, 'scenario=ready&energy=failing');
    const energy = card(page, 'energy');

    await expect(energy.locator('[data-failed]')).toContainText('The energy figures could not be read. Details are in the logs.');
    await expect(energy.getByRole('button', { name: 'Try again' })).toBeVisible();
    await expect(energy).not.toContainText('keeps no energy history');
    await expect(energy.locator('[data-unavailable]')).toHaveCount(0);
  });

  test('Try again asks at once, and a good read takes the error away', async ({ page }) => {
    await open(page, 'scenario=ready');
    await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as { energy: { history: (query: unknown) => Promise<unknown> } };
      Reflect.set(window, 'goodRead', api.energy.history);
      api.energy.history = () => Promise.reject(new Error('the daemon did not answer'));
    });
    await range(page, 'm5').click();
    const energy = card(page, 'energy');
    await expect(energy.locator('[data-failed]')).toBeVisible();

    await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as { energy: { history: (query: unknown) => Promise<unknown> } };
      api.energy.history = Reflect.get(window, 'goodRead') as typeof api.energy.history;
    });
    await energy.getByRole('button', { name: 'Try again' }).click();
    await expect(energy.locator('[data-failed]')).toHaveCount(0);
    await expect(energy.locator('[data-cost]')).toBeVisible();
  });

  test('the cost history link opens the Energy page', async ({ page }) => {
    await open(page, 'scenario=ready');
    await card(page, 'energy').getByRole('button', { name: 'Cost history' }).click();

    await expect(page.getByRole('heading', { level: 1, name: 'Energy' })).toBeVisible();
    expect(await page.evaluate(() => window.location.hash)).toBe('#/energy');
  });
});

test.describe('no_telemetry_endpoint_shows_reason_not_zero', () => {
  test('an engine that reports no speed says so with its reason in the speed card and the requests table', async ({ page }) => {
    await open(page, 'scenario=notel');
    const speed = card(page, 'speed');
    await expect(speed.getByText('not reported').first()).toBeVisible();
    await expect(speed).toContainText("does not read this engine's request figures");
    await expect(speed).not.toContainText(/\b0 tokens/);
    const main = card(page, 'requests').locator('[data-endpoint="main"]');
    await expect(main.getByText('not reported')).toBeVisible();
    await expect(main).not.toContainText('0 t/s');
    await expect(card(page, 'requests').locator('[data-why="main"]')).toContainText('The gateway counts Running, Waiting and Since start itself');
  });

  test('the reason is in the window\'s language for a code it knows', async ({ page }) => {
    await open(page, 'scenario=notel', 'dark', 'de');
    await expect(card(page, 'requests').locator('[data-why="main"]')).toContainText('Inference Brain liest die Anfragezahlen dieser Engine noch nicht');
    await expect(card(page, 'requests').locator('[data-endpoint="main"]').getByText('nicht gemeldet')).toBeVisible();
  });

  test('the sidecar has no counts the daemon publishes, and its engine declares a source: its cells are dashes, never zeros', async ({ page }) => {
    // The daemon publishes request counts for the model on the public port only (T-094), and the
    // sidecar's engine (FreeToken) declares a source, so there is no gap to state either.
    for (const query of ['scenario=ready', 'scenario=ready&activity=off']) {
      await open(page, query);
      const sidecar = card(page, 'requests').locator('[data-endpoint="sidecar"]');
      for (const index of [1, 2, 3, 4]) await expect(sidecar.getByRole('cell').nth(index)).toHaveText('–');
      await expect(card(page, 'requests').locator('[data-why="sidecar"]')).toHaveCount(0);
      await expect(card(page, 'requests')).toContainText('request counts for the main model only');
    }
  });

  test('a model that is not loaded has no endpoint row, and the card says so', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user');
    await expect(card(page, 'requests').locator('[data-endpoint]')).toHaveCount(0);
  });
});

test.describe('the gpu leases', () => {
  test('an active lease has "Take back"; it asks first and ends the lease', async ({ page }) => {
    await open(page, 'scenario=lease');
    const leases = card(page, 'leases');
    await expect(leases.locator('[data-lease-active]')).toContainText('render-job');
    const take = leases.getByRole('button', { name: 'Take back' });
    await take.click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Take the GPU back from render-job?');
    expect(await calls(page)).not.toContain('lease.revoke');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(take).toBeFocused();

    await take.click();
    await page.getByRole('dialog').getByRole('button', { name: 'Take GPU back' }).click();
    await expect.poll(() => calls(page)).toContain('lease.revoke');
    await expect(leases.locator('[data-lease-active]')).toHaveCount(0, { timeout: 8000 });
  });

  test('a refused take back says why under the head', async ({ page }) => {
    await open(page, 'scenario=lease');
    await refuseNext(page, 'The lease cannot be revoked right now (409).');
    await card(page, 'leases').getByRole('button', { name: 'Take back' }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Take GPU back' }).click();
    await expect(page.getByRole('alert').filter({ hasText: /\S/ })).toContainText('The lease cannot be revoked right now (409).');
  });

  test('the history lists each lease with its duration and how it ended, and the sum of today', async ({ page }) => {
    await open(page, 'scenario=ready');
    const leases = card(page, 'leases');
    const ended = leases.locator('[data-lease-ended]');
    await expect(ended).toHaveCount(4);
    await expect(ended.nth(0)).toContainText('10 min');
    await expect(ended.nth(0)).toContainText('returned the GPU');
    await expect(ended.nth(0)).toContainText('memory restored in 1.9 s');
    await expect(ended.nth(1)).toContainText('1 h 15 min');
    await expect(ended.nth(1)).toContainText('ended as agreed');
    await expect(ended.nth(2)).toContainText('taken back by the owner');
    await expect(ended.nth(3)).toContainText('ended without returning the GPU');
    await expect(leases.getByText(/^Today/)).toContainText('lent');
  });

  test('a daemon with no lease history says so instead of an empty list', async ({ page }) => {
    await open(page, 'scenario=ready&activity=off');
    const leases = card(page, 'leases');
    await expect(leases.locator('[data-lease-ended]')).toHaveCount(0);
    await expect(leases).toContainText('does not keep a list of earlier leases yet');
    await expect(leases.getByText(/^Today/)).toHaveCount(0);
    await expect(leases.locator('[data-lease-none]')).toBeVisible();
  });
});

test.describe('event_filter_and_log_search', () => {
  /** Adds a warning and an error to the daemon's events, as the next dashboard the shell pushes. */
  async function addLoudEvents(page: Page): Promise<void> {
    await page.evaluate(async () => {
      const fixture = Reflect.get(window, 'ibFixture') as {
        dashboard: () => Promise<{ events: { events: object[] }; sampled_at_ms: number }>;
        push: (event: unknown) => void;
      };
      const dashboard = await fixture.dashboard();
      const at = dashboard.sampled_at_ms;
      dashboard.events.events.push(
        { id: 901, timestamp_ms: at - 60_000, kind: 'preflight_warning', severity: 'warn', message: 'need 24.6 GiB free 22.7 GiB', model: null, pid: null, duration_ms: null },
        { id: 902, timestamp_ms: at - 30_000, kind: 'ninfer_install_failed', severity: 'error', message: 'nvcc not found, install aborted', model: null, pid: null, duration_ms: null },
      );
      fixture.push({ kind: 'dashboard', dashboard });
    });
  }

  test('the events filter keeps warnings, or errors, or all, and says when there are none', async ({ page }) => {
    await open(page, 'scenario=ready');
    const events = card(page, 'events');
    const rows = events.locator('[data-event]');
    const all = await rows.count();
    expect(all).toBeGreaterThanOrEqual(4);
    await events.getByRole('radio', { name: 'Warnings' }).click();
    await expect(events.locator('[data-events-empty]')).toHaveText('No warnings.');
    await events.getByRole('radio', { name: 'Errors' }).click();
    await expect(events.locator('[data-events-empty]')).toHaveText('No errors.');

    await addLoudEvents(page);
    await expect(events.locator('[data-event="error"]')).toHaveCount(1);
    await expect(events.locator('[data-event="error"]')).toContainText('nvcc not found, install aborted');
    await events.getByRole('radio', { name: 'Warnings' }).click();
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText('Memory check');
    await expect(rows.first()).toContainText('need 24.6 GiB free 22.7 GiB');
    await events.getByRole('radio', { name: 'All', exact: true }).click();
    await expect(rows).toHaveCount(all + 2);
    // The newest event is first.
    await expect(rows.first()).toHaveAttribute('data-event', 'error');
  });

  /**
   * Two memory checks of the daemon's log: one that carries the figures of the check
   * (`preflight_facts`, the same object the switch reply carries), and one of a daemon that wrote
   * the sentence alone.
   */
  async function addMemoryChecks(page: Page): Promise<void> {
    await page.evaluate(async () => {
      const fixture = Reflect.get(window, 'ibFixture') as {
        dashboard: () => Promise<{ events: { events: object[] }; sampled_at_ms: number }>;
        push: (event: unknown) => void;
      };
      const dashboard = await fixture.dashboard();
      const at = dashboard.sampled_at_ms;
      // The daemon's own sentence, in its words, of a launch that needs more than it will get.
      const words = (model: string): string => `model ${model} may not fit: it needs about 25190 MiB of VRAM and 23245 MiB are available to it`;
      dashboard.events.events.push(
        {
          id: 903,
          timestamp_ms: at - 40_000,
          kind: 'preflight_warning',
          severity: 'warn',
          message: words('aster-35b-a3b'),
          model: 'aster-35b-a3b',
          pid: null,
          duration_ms: null,
          preflight_facts: { model: 'aster-35b-a3b', estimate_mib: 25_190, available_mib: 23_245, weights_mib: 16_896, vram_total_mib: 32_768, ram_total_mib: 94_208, engine_holds_mib: 5_523 },
        },
        { id: 904, timestamp_ms: at - 20_000, kind: 'preflight_warning', severity: 'warn', message: words('borealis-27b'), model: 'borealis-27b', pid: null, duration_ms: null },
      );
      fixture.push({ kind: 'dashboard', dashboard });
    });
  }

  test('the memory check says the window\'s sentence with its figures, and the daemon\'s without them', async ({ page }) => {
    await open(page, 'scenario=ready');
    const events = card(page, 'events');
    await addMemoryChecks(page);
    const warned = events.locator('[data-event="warn"]');
    await expect(warned).toHaveCount(2);
    // The figures, worded as the preflight modal words them: the GiB figures of the window, not the
    // daemon's MiB sentence, and the model the finding names.
    const withFigures = warned.filter({ hasText: 'Aster 35B-A3B' });
    await expect(withFigures).toHaveCount(1);
    await expect(withFigures).toContainText('The memory check before the start measured');
    await expect(withFigures).toContainText(/needs about 24\.6\sGB of GPU memory\.\s22\.7\sGB are free for it\./);
    // An event of a daemon that wrote no figures keeps showing the daemon's own sentence.
    const withoutFigures = warned.filter({ hasText: 'model borealis-27b may not fit' });
    await expect(withoutFigures).toHaveCount(1);
  });

  test('the log filters by source, by level and above, and by search', async ({ page }) => {
    await open(page, 'scenario=ready');
    const log = card(page, 'log');
    const lines = log.locator('[data-log-line]');
    await expect(lines.first()).toBeVisible();
    // The tail would add lines while the filters are tried: hold it.
    await log.getByRole('switch', { name: 'Live' }).click();
    const everything = await lines.count();
    expect(everything).toBeGreaterThanOrEqual(150);

    await log.getByRole('radio', { name: 'Error' }).click();
    for (const level of await lines.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('data-log-line')))) expect(level).toBe('error');
    await log.getByRole('radio', { name: 'Warning' }).click();
    for (const level of await lines.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('data-log-line')))) expect(['warn', 'error']).toContain(level);
    await log.getByRole('radio', { name: 'Info' }).click();
    await expect(lines).toHaveCount(everything);

    await log.getByRole('radio', { name: 'sidecar' }).click();
    const sidecar = await lines.count();
    expect(sidecar).toBeLessThan(everything);
    expect(sidecar).toBeGreaterThan(0);
    await expect(lines.filter({ hasNotText: 'sidecar' })).toHaveCount(0);
    await log.getByRole('radio', { name: 'All', exact: true }).click();

    await log.getByRole('searchbox', { name: 'Search the logs' }).fill('SWITCH_DWELL');
    await expect(lines.first()).toContainText('switch_dwell');
    await expect(lines.filter({ hasNotText: 'switch_dwell' })).toHaveCount(0);
    await log.getByRole('searchbox', { name: 'Search the logs' }).fill('no line has this');
    await expect(log.locator('[data-log-empty]')).toHaveText('No line matches.');
  });

  test('a daemon with no log read says so and still opens the folder', async ({ page }) => {
    await open(page, 'scenario=ready&logs=off');
    const log = card(page, 'log');
    await expect(log.locator('[data-log-unavailable]')).toContainText('does not pass its logs to the window yet');
    await log.getByRole('button', { name: 'Open logs' }).click();
    await expect.poll(() => calls(page)).toContain('shell.openLogs');
  });

  test('Diagnostics leads to the diagnostics section of Settings', async ({ page }) => {
    await open(page, 'scenario=ready');
    await card(page, 'log').getByRole('button', { name: 'Diagnostics' }).click();
    await expect(page).toHaveURL(/#\/settings$/);
    await expect(page.locator('#diagnostics')).toBeInViewport();
  });
});

test.describe('live_log_tail_does_not_grow_without_bound', () => {
  test('the tail keeps at most 300 lines however long it runs, and Live off stops it', async ({ page }) => {
    await page.clock.install();
    await open(page, 'scenario=ready');
    const log = card(page, 'log');
    const lines = log.locator('[data-log-line]');
    await expect(lines).toHaveCount(200);

    // 400 s at one read every 2 s brings about 270 new lines on top of the 200 it has.
    await page.clock.runFor(400_000);
    await expect.poll(() => lines.count()).toBe(300);
    await page.clock.runFor(60_000);
    expect(await lines.count()).toBe(300);

    await log.getByRole('switch', { name: 'Live' }).click();
    const newest = await lines.first().innerText();
    await page.clock.runFor(60_000);
    expect(await lines.first().innerText(), 'Live off holds the tail').toBe(newest);
    await log.getByRole('switch', { name: 'Live' }).click();
    await page.clock.runFor(10_000);
    await expect.poll(async () => lines.first().innerText()).not.toBe(newest);
    expect(await lines.count()).toBeLessThanOrEqual(300);
  });

  test('a reader who scrolls away is not moved: new lines wait behind a button', async ({ page }) => {
    await page.clock.install();
    await open(page, 'scenario=ready');
    const log = card(page, 'log');
    const scroller = log.getByRole('log');
    await scroller.evaluate((element) => {
      element.scrollTop = 120;
    });
    await page.clock.runFor(30_000);
    const waiting = log.getByRole('button', { name: /new lines$/ });
    await expect(waiting).toBeVisible();
    await waiting.click();
    await expect(waiting).toHaveCount(0);
    expect(await scroller.evaluate((element) => element.scrollTop)).toBe(0);
  });
});

test.describe('table_view_matches_the_chart_data', () => {
  test('the table of the speed chart has the numbers of the history, one row per slot, empty where there is a gap', async ({ page }) => {
    // `requests=off`: the engine reports nothing per request, so the chart and its table are the
    // 5-second history — the fallback AA6 keeps, and the subject of this test.
    await open(page, 'scenario=ready&requests=off');
    const speed = card(page, 'speed');
    const expected = await page.evaluate(async () => {
      const fixture = Reflect.get(window, 'ibFixture') as { telemetryHistory: () => Promise<{ samples: { decode_tps: number | null }[] }> };
      const history = await fixture.telemetryHistory();
      return history.samples.map((sample) => (sample.decode_tps !== null && sample.decode_tps > 0 ? sample.decode_tps : null));
    });
    await speed.getByRole('button', { name: 'Show as table' }).click();
    const rows = speed.locator('tbody tr');
    await expect(rows).toHaveCount(720);
    const cells = await rows.evaluateAll((nodes) => nodes.map((row) => row.querySelectorAll('td')[0]?.textContent ?? ''));
    expect(cells.filter((text) => text !== '')).toHaveLength(expected.filter((value) => value !== null).length);
    const first = expected.find((value) => value !== null);
    const firstShown = cells.find((text) => text !== '');
    expect(Number(firstShown)).toBeCloseTo(first ?? Number.NaN, 0);
    // The column names the series: the 5-second throughput the card fell back to.
    await expect(speed.getByRole('columnheader', { name: 'Throughput (5 s mean)' })).toBeVisible();
    await speed.getByRole('button', { name: 'Show as chart' }).click();
    await expect(speed.getByRole('img')).toBeVisible();
  });

  test('the energy table shows the watts of every bucket of the range, and the chart reads out its mean and peak', async ({ page }) => {
    await open(page, 'scenario=ready');
    const energy = card(page, 'energy');
    await expect(energy.getByRole('img')).toHaveAttribute('aria-label', /^Power, CPU and GPU together, in the last 1 h: mean \d+ watts, peak \d+ watts$/);
    await energy.getByRole('button', { name: 'Show as table' }).click();
    // one hour in buckets of a minute; the bucket that holds now is the sixtieth or the sixty-first
    expect(await energy.locator('tbody tr').count()).toBeGreaterThanOrEqual(60);
    expect(await energy.locator('tbody tr').count()).toBeLessThanOrEqual(61);
    await expect(energy.getByRole('columnheader', { name: /^Power/ })).toBeVisible();
    await energy.getByRole('button', { name: 'Show as chart' }).click();
    await expect(energy.getByRole('img')).toBeVisible();
  });
});

test.describe('the daemon is gone', () => {
  test('the page says so and shows no card with numbers; it returns with the daemon', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=daemon-gone&theme=dark&lang=en#/activity');
    await ready(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Activity');
    for (const name of CARDS) await expect(card(page, name), name).toHaveCount(0);
    await playScenario(page, 'ready');
    await expect(card(page, 'speed')).toBeVisible();
  });
});
