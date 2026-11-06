import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, sentCalls, seriousViolations, settled, slowCalls } from './helpers.ts';

// The strip of the running model (Task FT3): one row at the top of the start page that carries the
// model's name (and the switch that hides behind it), its state with the time it has run, the three
// figures Tokens/s, Requests and First token, and the actions of the state. The figures are the
// daemon's own: the tokens per second of the last measurement, the public port's requests of the
// last hour, and the median time to the first token of the model's last 20 requests — "–" with the
// reason when a value is not there. The quick test of the Connect card opens its answer inside this
// row. Structure is asserted; the review pictures go to `target/agent/shots/ft3-*.png`.

/** Where the task's review shots go. `target/` is ignored by git. */
const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

function shot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `${name}.png`);
}

type Theme = 'dark' | 'light';
type Lang = 'en' | 'de';
/** A third of the checks runs in the pseudo-locale, which is 40 % longer than the English. */
type AnyLang = Lang | 'xx';
interface Size {
  readonly width: number;
  readonly height: number;
}

const SIZES = { narrow: { width: 1280, height: 860 }, wide: { width: 2000, height: 1100 } } as const satisfies Record<string, Size>;

/** Opens the start page of `scenario` at `size`, in the dark theme and `lang`. */
async function open(page: Page, scenario: string, lang: AnyLang = 'en', size: Size = SIZES.narrow, theme: Theme = 'dark'): Promise<void> {
  await page.setViewportSize(size);
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?scenario=${scenario}&theme=${theme}&lang=${lang}#/`);
  await ready(page);
  await settled(page);
}

const strip = (page: Page): Locator => page.getByRole('region', { name: /^(Running model|Laufendes Modell)$/ });
const name = (page: Page): Locator => page.locator('[data-strip-name]');
/** One figure of the row, by what it is: its label, its value, and the reason under an empty one.
 *  The mark it carries is the one thing no language changes. */
const figure = (page: Page, id: 'tps' | 'requests' | 'ttft'): Locator => strip(page).locator(`[data-strip-figure="${id}"]`);
const connect = (page: Page): Locator => page.getByRole('region', { name: /^(Connect|Verbinden)$/ });
const button = (page: Page, label: string | RegExp): Locator => page.getByRole('button', { name: label });

test.describe('the row of the running model', () => {
  test('says the model, what it is, and its state with the time since it loaded', async ({ page }) => {
    await open(page, 'ready');

    // The name is the row's heading for a screen reader, and the picker for the eye.
    await expect(page.locator('main h1')).toHaveCount(1);
    await expect(page.locator('main h1')).toHaveText('Aster 35B-A3B');
    await expect(name(page)).toHaveText('Aster 35B-A3B');
    await expect(name(page)).toHaveAttribute('aria-haspopup', 'listbox');
    await expect(name(page)).toHaveAttribute('title', 'Switch model');
    // Quant, parameter size, context window, engine: what the model is, in one line.
    await expect(strip(page).locator('.ib-strip-sub')).toHaveText('Q4_K_XL · 35B-A3B · 256K context · llama.cpp');
    await expect(strip(page).getByText(/^Ready · 1\s?h$/)).toBeVisible();
    await expect(strip(page).getByRole('button', { name: 'Test', exact: true })).toBeVisible();
    await expect(strip(page).getByRole('button', { name: 'Stop', exact: true })).toBeVisible();
    await expect(strip(page).getByRole('button', { name: 'More actions' })).toBeVisible();
    // The head it replaces is gone: no state line with facts, no separate "Switch model" button.
    await expect(page.getByRole('button', { name: 'Switch model' })).toHaveCount(0);
  });

  test('says the same in German, with the German number of the context', async ({ page }) => {
    await open(page, 'ready', 'de');

    await expect(strip(page).locator('.ib-strip-sub')).toHaveText('Q4_K_XL · 35B-A3B · 256K Kontext · llama.cpp');
    await expect(strip(page).getByText(/^Bereit · 1\s?Std\.$/)).toBeVisible();
    await expect(strip(page).getByRole('button', { name: 'Testen', exact: true })).toBeVisible();
    await expect(strip(page).getByRole('button', { name: 'Stopp', exact: true })).toBeVisible();
    await expect(name(page)).toHaveAttribute('title', 'Modell wechseln');
  });

  test('the three figures: the speed now, the port\'s hour, the median of the first token', async ({ page }) => {
    await open(page, 'ready');

    // The same last reading the speed card shows.
    await expect(figure(page, 'tps')).toContainText('128');
    await expect(figure(page, 'requests')).toContainText('3');
    // The fixture's 32 requests: 18 of the last 20 report a time, all as estimates.
    await expect(figure(page, 'ttft')).toContainText(/≈\s0\.14\s?s/);
    await expect(figure(page, 'ttft')).toHaveAttribute('title', /last 20 requests/);
    await expect(figure(page, 'tps')).toHaveAttribute('title', /decoding/);
  });

  test('der erste Token heißt auf Deutsch Median der letzten 20 Anfragen', async ({ page }) => {
    await open(page, 'ready', 'de');

    await expect(figure(page, 'ttft')).toContainText(/≈\s0,14\s?s/);
    await expect(figure(page, 'ttft')).toHaveAttribute('title', 'Zeit bis zum ersten Token, Median der letzten 20 Anfragen');
    await expect(figure(page, 'requests')).toContainText('3');
  });

  test('names why a figure is empty when the engine reports nothing, and keeps the port\'s count', async ({ page }) => {
    await open(page, 'notel');

    await expect(figure(page, 'tps')).toContainText('–');
    await expect(figure(page, 'tps')).toContainText('not reported');
    await expect(figure(page, 'ttft')).toContainText('–');
    await expect(figure(page, 'ttft')).toContainText('not reported');
    await expect(figure(page, 'requests')).toContainText('7');
    await expect(strip(page).locator('.ib-strip-sub')).toHaveText('AWQ 4-bit · 27B · 256K context · vLLM');
  });

  test('of a model that loads: the percent in the state, a thin bar, and Cancel alone', async ({ page }) => {
    await open(page, 'loading');

    await expect(strip(page).getByText(/^Loading · 50\s?%$/)).toBeVisible();
    const bar = strip(page).getByRole('progressbar');
    await expect(bar).toHaveAttribute('aria-valuenow', '50');
    await expect(bar).toHaveAccessibleName('The model is loading: 50%');
    await expect(button(page, 'Cancel')).toBeVisible();
    await expect(strip(page).getByRole('button')).toHaveCount(2);
    await expect(figure(page, 'tps')).toContainText('not measured');
  });

  test('of a model that sleeps wakes it, of one that is lent takes the GPU back, of one that failed tries again', async ({ page }) => {
    await open(page, 'sleeping');
    await expect(strip(page).getByText(/^Sleeping · memory saved$/)).toBeVisible();
    await expect(button(page, 'Wake model')).toBeVisible();
    await expect(figure(page, 'tps')).toContainText('asleep');

    await open(page, 'lease');
    await expect(strip(page).getByText(/^GPU lent · to render-job · \d+\s?min$/)).toBeVisible();
    await expect(button(page, 'Take GPU back')).toBeVisible();
    await expect(figure(page, 'ttft')).toContainText('paused');

    await open(page, 'failed');
    await expect(strip(page).getByText(/^Failed · stopped unexpectedly$/)).toBeVisible();
    await expect(button(page, 'Try again')).toBeVisible();
    await expect(button(page, 'Open logs')).toBeVisible();
    await expect(strip(page).getByRole('button', { name: 'Test', exact: true })).toHaveCount(0);
  });

  test('the name opens the list of the models, and a choice starts that model', async ({ page }) => {
    await open(page, 'ready');

    await name(page).click();
    const list = page.getByRole('listbox');
    await expect(list).toBeVisible();
    await expect(list.locator('[role="option"]').filter({ hasText: 'Aster 35B-A3B' })).toHaveAttribute('aria-selected', 'true');
    await page.keyboard.press('Escape');
    await expect(list).toHaveCount(0);

    // The same list opens from the menu entry, which is where the head had "Switch model".
    await button(page, 'More actions').click();
    await page.getByRole('menuitem', { name: 'Switch model' }).click();
    await expect(list).toBeVisible();
    await page.keyboard.press('Escape');
  });

  test('the menu holds the switch, the restart, the fallback and the logs, and no stop button of its own', async ({ page }) => {
    await open(page, 'ready');

    await button(page, 'More actions').click();
    await expect(page.getByRole('menuitem')).toHaveText([
      'Switch model',
      'Restart model',
      'Switch to the fallback model (Gale Code 24B)',
      'Open logs',
    ]);
    await page.keyboard.press('Escape');
    // The row's Stop button unloads the model; nothing on the page puts it to sleep by hand (T-097).
    await expect(page.getByRole('menuitem', { name: /Stop/i })).toHaveCount(0);
    await expect(page.getByRole('button', { name: /sleep|schlaf/i })).toHaveCount(0);
  });

  test('the row is quiet while a call of the page has not answered', async ({ page }) => {
    await open(page, 'ready');
    await slowCalls(page, 1500);

    await button(page, 'More actions').click();
    await page.getByRole('menuitem', { name: 'Restart model' }).click();

    // The name, the Stop button and the Test button wait as one: the page has a call running.
    await expect(name(page)).toBeDisabled();
    await expect(strip(page).getByRole('button', { name: 'Stop', exact: true })).toBeDisabled();
    await expect(strip(page).getByRole('button', { name: 'Test', exact: true })).toBeDisabled();
    expect(await sentCalls(page)).toEqual([{ action: 'control', command: { action: 'restart' } }]);
  });
});

test.describe('the quick test inside the row', () => {
  test('Test opens the answer under the figures, with the time, the message that was sent, and the field', async ({ page }) => {
    await open(page, 'ready');

    // The test row left the Connect card: the card is the three values, nothing else.
    await expect(connect(page).getByRole('button', { name: 'Test', exact: true })).toHaveCount(0);
    await expect(connect(page).getByLabel('Test message')).toHaveCount(0);

    await strip(page).getByRole('button', { name: 'Test', exact: true }).click();
    await expect(strip(page).getByText('Waiting for the answer')).toBeVisible();
    await expect(strip(page).getByText('“The local connection is up and answering.”')).toBeVisible();
    await expect(strip(page).getByText(/^0\.\d\d\ss$/)).toBeVisible();
    await expect(strip(page).getByText('Gesendet: „Antworte mit einem kurzen Satz.“')).toHaveCount(0);
    await expect(strip(page).getByText('Sent: “Reply with one short sentence.”')).toBeVisible();
    await expect(strip(page).getByText('Nothing is saved.')).toBeVisible();
    expect(await calls(page)).toContain('dispatch sample_inference');

    // "Your own text …" opens the field, filled with the sample message, and a send goes through it.
    await strip(page).getByRole('button', { name: 'Your own text …' }).click();
    const field = strip(page).getByLabel('Test message');
    await expect(field).toHaveValue('Reply with one short sentence.');
    await field.fill('Say it in five words.');
    await strip(page).getByRole('button', { name: 'Test', exact: true }).nth(1).click();
    await expect(strip(page).getByText('“The local connection is up and answering.”')).toBeVisible();
    await expect(strip(page).getByText('Sent: “Say it in five words.”')).toBeVisible();

    // Closing takes the answer away; the row stands as it did.
    await strip(page).getByRole('button', { name: 'Close answer' }).click();
    await expect(strip(page).getByText('Sent: “Say it in five words.”')).toHaveCount(0);
    await settled(page);
    await page.screenshot({ path: shot('ft3-test-shown-audit') });
  });

  test('says in German what was sent, and keeps the decimal comma', async ({ page }) => {
    await open(page, 'ready', 'de');

    await strip(page).getByRole('button', { name: 'Testen', exact: true }).click();
    await expect(strip(page).getByText('„Die lokale Verbindung steht und antwortet.“')).toBeVisible();
    await expect(strip(page).getByText(/^0,\d\d\ss$/)).toBeVisible();
    await expect(strip(page).getByText('Gesendet: „Antworte mit einem kurzen Satz.“')).toBeVisible();
    await expect(strip(page).getByText('Nichts wird gespeichert.')).toBeVisible();
    await strip(page).getByRole('button', { name: 'Eigener Text …' }).click();
    await expect(strip(page).getByLabel('Testnachricht')).toHaveValue('Antworte mit einem kurzen Satz.');
  });

  test('a test the gateway turned away says why, in the window\'s words, inside the row', async ({ page }) => {
    await open(page, 'ready');
    await refuseNext(page, 'The port is switching models; ask again in half a minute.', 'job');

    await strip(page).getByRole('button', { name: 'Test', exact: true }).click();

    await expect(strip(page).getByText('The port is switching models; ask again in half a minute.')).toBeVisible();
  });
});

test.describe('the row in the window', () => {
  test('fits at 1280, 2000 and in a small window, in three languages, and is clean', async ({ page }) => {
    for (const lang of ['en', 'de', 'xx'] as AnyLang[]) {
      for (const scenario of ['ready', 'notel', 'loading', 'lease', 'sleeping', 'failed', 'stopped-by-user']) {
        for (const size of [SIZES.narrow, SIZES.wide, { width: 800, height: 520 }, { width: 720, height: 450 }]) {
          await open(page, scenario, lang, size);
          expect(await overflow(page), `${scenario} ${lang} ${String(size.width)}`).toBeLessThanOrEqual(0);
          const stuck = await page.evaluate(() => {
            const found: string[] = [];
            for (const card of document.querySelectorAll('main section')) {
              const edge = card.getBoundingClientRect().right;
              for (const child of card.querySelectorAll('*')) {
                const box = child.getBoundingClientRect();
                if (box.width > 0 && box.right > edge + 1) found.push(`${child.tagName} ${child.textContent.slice(0, 24)}`);
              }
            }
            return found;
          });
          expect(stuck, `${scenario} ${lang} ${String(size.width)}`).toEqual([]);
        }
      }
    }
  });

  test('has nothing serious for axe, wide and narrow, in English and in German', async ({ page }) => {
    for (const lang of ['en', 'de'] as Lang[]) {
      for (const size of [SIZES.narrow, SIZES.wide]) {
        for (const scenario of ['ready', 'notel', 'loading', 'lease', 'sleeping', 'failed']) {
          await open(page, scenario, lang, size);
          expect(await seriousViolations(page), `${scenario} ${lang} ${String(size.width)}`).toEqual([]);
        }
      }
    }
  });

  test('the state of the row is what the sidebar says, in one voice', async ({ page }) => {
    await open(page, 'ready', 'de');

    await expect(page.getByRole('complementary').getByText('Bereit')).toBeVisible();
    await expect(strip(page).getByText(/^Bereit · 1\s?Std\.$/)).toBeVisible();
  });
});

/**
 * What the row draws, measured in the page: the four groups of the row, where they stand and whether
 * any word is cut. A group that overlaps its neighbour, a word whose box is wider than the space it
 * was given, and a group that stands outside the card are all named; the row's shape (one line, or
 * the figures in a hairline row under the rest) is read from the lines the groups fall on.
 */
interface Geometry {
  readonly card: { readonly x: number; readonly y: number; readonly w: number; readonly h: number };
  readonly groups: readonly (readonly [string, { readonly x: number; readonly y: number; readonly w: number; readonly h: number }])[];
  readonly lines: number;
  readonly outside: readonly string[];
  readonly overlap: readonly string[];
  readonly clipped: readonly string[];
}

async function geometry(page: Page): Promise<Geometry> {
  return page.evaluate(() => {
    const card = document.querySelector('.ib-strip');
    const rect = (el: Element) => {
      const box = el.getBoundingClientRect();
      return { x: Math.round(box.x), y: Math.round(box.y), w: Math.round(box.width), h: Math.round(box.height) };
    };
    if (card === null) throw new Error('no strip on the page');
    const box = rect(card);
    const names = ['ib-strip-id', 'ib-strip-pill', 'ib-strip-figs', 'ib-strip-acts'];
    const groups: [string, { x: number; y: number; w: number; h: number }][] = [];
    for (const name of names) {
      const el = card.querySelector(`.${name}`);
      if (el === null) throw new Error(`the row holds no ${name}`);
      groups.push([name, rect(el)]);
    }
    const outside: string[] = [];
    const overlap: string[] = [];
    for (const [name, g] of groups) {
      if (g.x < box.x - 1 || g.x + g.w > box.x + box.w + 1) outside.push(`${name} crosses the card`);
    }
    groups.forEach(([na, ga], a) => {
      groups.forEach(([nb, gb], b) => {
        if (b > a && ga.x < gb.x + gb.w - 1 && gb.x < ga.x + ga.w - 1 && ga.y < gb.y + gb.h - 1 && gb.y < ga.y + ga.h - 1) {
          overlap.push(`${na} over ${nb}`);
        }
      });
    });
    const clipped: string[] = [];
    for (const el of card.querySelectorAll('.ib-strip-name > span, .ib-strip-sub, .ib-strip-pill, .ib-strip-fig > span, .ib-strip-figure, .ib-strip-fig > em, .ib-strip-acts button')) {
      if (el.scrollWidth > el.clientWidth + 1) clipped.push(`${el.className}: ${el.textContent.slice(0, 30)}`);
    }
    // The lines the groups fall on: two groups whose top edges differ by more than half a line are on
    // different lines.
    const tops = groups.map(([, g]) => g.y).sort((a, b) => a - b);
    let lines = 0;
    let last = -100;
    tops.forEach((top) => {
      if (top - last > 16) lines += 1;
      last = top;
    });
    return { card: box, groups, lines, outside, overlap, clipped };
  });
}

test.describe('the shape of the row', () => {
  for (const lang of ['en', 'de'] as Lang[]) {
    for (const [name, size] of [['1280', SIZES.narrow], ['2000', SIZES.wide]] as const) {
      test(`draws in ${name} (${lang}) with no word cut and no group on top of another`, async ({ page }) => {
        await open(page, 'ready', lang, size);

        const seen = await geometry(page);
        expect(seen.outside, `${lang} ${name}`).toEqual([]);
        expect(seen.overlap, `${lang} ${name}`).toEqual([]);
        expect(seen.clipped, `${lang} ${name}`).toEqual([]);
        // The mockup's shape: one line at a wide card, the figures in a line of their own below 1060 px.
        expect(seen.lines, `${lang} ${name}`).toBe(name === '2000' ? 1 : 2);
        console.log(`strip ${lang} ${name}: card ${String(seen.card.w)} x ${String(seen.card.h)}, lines ${String(seen.lines)}`, seen.groups.map(([g, b]) => `${g} ${String(b.w)}x${String(b.h)}`).join(', '));
      });
    }
  }

  test('of a model that loads keeps the bar inside the card, of a model without figures keeps the dashes', async ({ page }) => {
    for (const scenario of ['loading', 'notel', 'lease']) {
      await open(page, scenario, 'en', SIZES.narrow);
      const seen = await geometry(page);

      expect(seen.outside, scenario).toEqual([]);
      expect(seen.overlap, scenario).toEqual([]);
      expect(seen.clipped, scenario).toEqual([]);
    }
  });
});

test.describe('the review pictures', () => {
  // Dark, EN and DE, at 1280 x 860 and 2000 x 1100: the normal row, the answer of a test open, a
  // model that loads, and a model whose engine reports no figures. `ft3-<state>-<lang>-<width>.png`.
  for (const lang of ['en', 'de'] as Lang[]) {
    for (const width of [1280, 2000] as const) {
      const size = width === 1280 ? SIZES.narrow : SIZES.wide;

      test(`ready ${lang} ${String(width)}`, async ({ page }) => {
        await open(page, 'ready', lang, size);
        await page.screenshot({ path: shot(`ft3-ready-${lang}-${String(width)}`) });
      });

      test(`test answer shown ${lang} ${String(width)}`, async ({ page }) => {
        await open(page, 'ready', lang, size);
        await strip(page).getByRole('button', { name: lang === 'en' ? 'Test' : 'Testen', exact: true }).click();
        await expect(strip(page).getByText(lang === 'en' ? 'Sent: “Reply with one short sentence.”' : 'Gesendet: „Antworte mit einem kurzen Satz.“')).toBeVisible();
        await settled(page);
        await page.screenshot({ path: shot(`ft3-test-${lang}-${String(width)}`) });
      });

      test(`loading ${lang} ${String(width)}`, async ({ page }) => {
        await open(page, 'loading', lang, size);
        await page.screenshot({ path: shot(`ft3-loading-${lang}-${String(width)}`) });
      });

      test(`no telemetry ${lang} ${String(width)}`, async ({ page }) => {
        await open(page, 'notel', lang, size);
        await page.screenshot({ path: shot(`ft3-notel-${lang}-${String(width)}`) });
      });
    }
  }
});
