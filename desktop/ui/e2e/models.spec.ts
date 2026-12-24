import { expect, test, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Models screen: structure is asserted, screenshots go to target/desktop-shots/models/ for the
// visual protocol (`pnpm compare models ready dark`): `models-<scenario>-<theme>-<lang>.png` at
// 1440 x 900, `-small` (800 x 520), `-zoom200` (a 720 x 450 window at 2x) and the pseudo-locale
// `xx`; `models-list-...` is the list view.

type Theme = (typeof THEMES)[number];

/** Opens the Models page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/models`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const cards = (page: Page) => page.getByRole('main').getByRole('list').getByRole('listitem');
/** The list of models is the page's real `<table>`; the suggestions under it are a grid with table roles. */
const rows = (page: Page) => page.locator('table').getByRole('row').filter({ has: page.getByRole('cell') });
const card = (page: Page, name: string) => cards(page).filter({ has: page.getByRole('heading', { name }) });
/** A toast that has to be seen is an alert; one that only informs is an item of the list. */
const toasts = (page: Page) => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');
const alerts = (page: Page) => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('alert');
const hash = (page: Page) => page.evaluate(() => window.location.hash);

/** The fixture's own API object, overridden for one call: a refusal the scenarios do not have. */
function refuseDispatch(page: Page, words: string): Promise<void> {
  return page.evaluate((message) => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    api.dispatch = () => Promise.reject(new Error(message));
  }, words);
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`ready in ${theme} and ${lang}: cards, no overflow, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=ready&lang=${lang}`, theme);
      await expect(cards(page)).toHaveCount(9);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath('models', 'models', `ready-${theme}-${lang}`) });

      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('models', 'models', `ready-${theme}-${lang}-small`) });

      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test(`the list in ${theme} and ${lang}: no overflow at 1440, 1000 and 800, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=ready&lang=${lang}&view=list`, theme);
      await expect(rows(page)).toHaveCount(9);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath('models', 'models', `list-${theme}-${lang}`) });

      for (const [width, height, name] of [
        [1000, 700, 'medium'],
        [800, 520, 'small'],
      ] as const) {
        await page.setViewportSize({ width, height });
        await settled(page);
        expect(await overflow(page), `${String(width)} px`).toBeLessThanOrEqual(0);
        await page.screenshot({ path: shotPath('models', 'models', `list-${theme}-${lang}-${name}`) });
      }
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('a 720 x 450 window at 200 % zoom does not overflow', async ({ browser, baseURL }) => {
  const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2, baseURL });
  const page = await context.newPage();
  await open(page, 'scenario=ready&lang=en');
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath('models', 'models', 'ready-dark-en-zoom200') });
  await context.close();
});

test.describe('the rows', () => {
  test('cards and list show the same models, in the same order', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const names = await cards(page).getByRole('heading').allTextContents();
    expect(names).toHaveLength(9);
    expect(names[0]).toBe('Swift 1.5 IQ3_S');

    await page.getByRole('radio', { name: 'List' }).click();
    await expect(rows(page)).toHaveCount(9);
    const listed = await rows(page).getByRole('button', { name: /^[A-Z]/ }).allTextContents();
    expect(listed.filter((text) => names.includes(text))).toEqual(names);
  });

  test('the view is chosen with two icons, remembered through the preferences, and kept across pages', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const group = page.getByRole('radiogroup', { name: 'View' });
    await expect(group.getByRole('radio', { name: 'Cards' })).toBeChecked();
    expect(await calls(page)).not.toContain('prefs.set');

    await group.getByRole('radio', { name: 'List' }).click();
    await expect(group.getByRole('radio', { name: 'List' })).toBeChecked();
    await expect(page.getByRole('table', { name: 'Models on this PC' })).toBeVisible();
    expect(await calls(page)).toContain('prefs.set');
    const saved = await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { prefs: { get: () => Promise<{ models_view: string }> } };
      return (await api.prefs.get()).models_view;
    });
    expect(saved).toBe('list');

    await page.getByRole('navigation', { name: 'Sections' }).getByRole('link', { name: 'Engines' }).click();
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('link', { name: /^Models/ }).click();
    await expect(page.getByRole('table', { name: 'Models on this PC' })).toBeVisible();

    await group.getByRole('radio', { name: 'Cards' }).click();
    await expect(cards(page)).toHaveCount(9);
  });

  test('a card opens its model, by mouse and by keyboard, and its action does not', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await card(page, 'Borealis 27B').getByRole('button', { name: 'Borealis 27B', exact: true }).click();
    expect(await hash(page)).toBe('#/models/borealis-27b');
    await expect(page.getByRole('navigation', { name: 'You are here' })).toContainText('Borealis 27B');

    await page.goBack();
    await expect(cards(page)).toHaveCount(9);
    await card(page, 'Dune Scout 17B-16E').getByRole('button', { name: 'Dune Scout 17B-16E', exact: true }).focus();
    await page.keyboard.press('Enter');
    expect(await hash(page)).toBe('#/models/dune-scout-17b');

    await page.goBack();
    await page.getByRole('radio', { name: 'List' }).click();
    await rows(page).filter({ hasText: 'Halo E4B' }).getByRole('button', { name: 'Halo E4B', exact: true }).click();
    expect(await hash(page)).toBe('#/models/halo-e4b');
  });

  test('the focus ring draws round the whole card', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.keyboard.press('Tab');
    const button = card(page, 'Aster 35B-A3B').getByRole('button', { name: 'Aster 35B-A3B', exact: true });
    await button.focus();
    await page.keyboard.press('Tab');
    await button.focus();
    const ring = await button.evaluate((element) => {
      const after = getComputedStyle(element, '::after');
      return { width: after.outlineWidth, style: after.outlineStyle, box: element.closest('article')?.getBoundingClientRect().width ?? 0, inner: parseFloat(after.width) };
    });
    expect(ring.style).toBe('solid');
    expect(ring.width).toBe('2px');
    // inside the card's 1 px border on each side
    expect(Math.abs(ring.box - ring.inner - 2)).toBeLessThan(0.5);
    await settled(page);
    await page.screenshot({ path: shotPath('models', 'models', 'focus-dark-en') });
  });
});

test.describe('the verdicts', () => {
  test('say the fit the daemon judged in words and in a glyph, and the bar reads out its numbers', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    // A placed launch says where it stands, figures first, as its bar's label does.
    await expect(card(page, 'Aster 35B-A3B')).toContainText(/\d\sGB graphics card/);
    await expect(card(page, 'Dune Scout 17B-16E')).toContainText(/GB graphics card · [\d.]+\sGB system memory/);
    // The daemon judges every engine by its own rule: the PolyStrata pack whose experts
    // the card's cache cannot all hold is system memory, the vLLM row whose weights alone are past
    // its share of the card is too big, and the rows with no figures to place (Gale, whose file is
    // still downloading, and the FreeToken row that moves weights off its card, which no source
    // says by how much) are the ones the window says nothing about.
    await expect(card(page, 'Borealis 27B')).toContainText('Not judged yet');
    await expect(card(page, 'Ember Flash')).toContainText(/GB graphics card · [\d.]+\sGB system memory/);
    await expect(card(page, 'Fjord 120B')).toContainText('Does not fit · 34.4 GB too much');
    await expect(card(page, 'Cinder 27B')).toContainText('Engine missing: vLLM is not installed');

    // The parts the daemon placed: weights, cache and allowance on the card, and what memory holds.
    await expect(card(page, 'Aster 35B-A3B').getByRole('img')).toHaveAttribute('aria-label', /^27\.4\sGB graphics card$/);
    await expect(card(page, 'Dune Scout 17B-16E').getByRole('img')).toHaveAttribute('aria-label', /3\sGB graphics card · 65\.4\sGB system memory/);
    // The Pack split: `weights_gpu_mib: 24576` (the dense part and the 12288 MiB of experts the
    // card's cache holds), `kv_mib: 1024`, `overhead_mib: 6144` (4096 of reserve and the 2048
    // allowance) on the card, `weights_ram_mib: 77824` of experts in the file cache.
    await expect(card(page, 'Ember Flash').getByRole('img')).toHaveAttribute('aria-label', /31\sGB graphics card · 76\sGB system memory/);
    // Past its share: `weights_gpu_mib: 64921, kv_mib: null, overhead_mib: 2048` (a vLLM directory
    // states no cache) is 66969 MiB meant for the card; the bar draws it full to the budget
    // (31744 MiB) and the rest as what does not fit.
    await expect(card(page, 'Fjord 120B').getByRole('img')).toHaveAttribute('aria-label', /31\sGB on the graphics card, 34\.4\sGB do not fit/);
    await expect(card(page, 'Gale Code 24B').getByRole('img')).toHaveAttribute('aria-label', /No size known/);
  });

  test('colour is not the only carrier: each verdict differs in its words and its glyph', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const glyphs = async (name: string): Promise<string[]> =>
      card(page, name).locator('svg[data-glyph]').evaluateAll((svgs) => svgs.map((svg) => svg.getAttribute('data-glyph') ?? ''));
    expect(await glyphs('Dune Scout 17B-16E')).toContain('half');
    expect(await glyphs('Aster 35B-A3B')).toContain('ready');
    expect(await glyphs('Borealis 27B')).toContain('none');
    expect(await glyphs('Fjord 120B')).toContain('failed');
    // The row the daemon served no verdict for is the one that carries the quiet glyph.
    expect(await glyphs('Gale Code 24B')).toContain('none');
    await expect(card(page, 'Cinder 27B').locator('svg.lucide-triangle-alert')).toHaveCount(1);
  });

  test('the running model, the sidecar and the download are pills, not buttons', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await expect(card(page, 'Swift 1.5 IQ3_S')).toContainText('Ready');
    await expect(card(page, 'Swift 1.5 IQ3_S').getByRole('button', { name: /^(Load|Switch)/ })).toHaveCount(0);
    await expect(card(page, 'Halo E4B')).toContainText('Approval');
    const gale = card(page, 'Gale Code 24B');
    await expect(gale).toContainText('Downloading');
    await expect(gale.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '38');
    await expect(gale).toHaveText(/38%\s·\s6\.4\sGB of 16\.8\sGB/);
  });

  test('the engine that is missing offers its setup, not a load', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const cinder = card(page, 'Cinder 27B');
    await expect(cinder.getByRole('button', { name: /^Load|^Switch/ })).toHaveCount(0);
    await cinder.getByRole('button', { name: /Set up vLLM/ }).click();
    expect(await hash(page)).toBe('#/engines');
  });
});

test.describe('filter, search and sort', () => {
  test('the chips count and narrow; a search reads key, name, alias and repository', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const chips = page.getByRole('tablist', { name: 'Filter' });
    await expect(chips.getByRole('tab', { name: 'All 9' })).toHaveAttribute('aria-selected', 'true');
    await expect(chips.getByRole('tab', { name: 'Ready to start 6' })).toBeVisible();
    await expect(chips.getByRole('tab', { name: 'Needs attention 2' })).toBeVisible();

    await chips.getByRole('tab', { name: /Needs attention/ }).click();
    await expect(cards(page)).toHaveCount(2);
    await expect(page.getByRole('main').getByRole('status')).toHaveText('2 models shown');

    const find = page.getByRole('searchbox', { name: 'Filter models' });
    await find.fill('fjord');
    await expect(cards(page)).toHaveCount(1);
    await find.fill('Dune-Scout');
    await expect(page.getByText('Nothing matches “Dune-Scout” here.')).toBeVisible();

    await page.getByRole('button', { name: 'Show all models' }).click();
    await expect(cards(page)).toHaveCount(9);
    await expect(find).toHaveValue('');

    await find.fill('acme-labs/halo');
    await expect(cards(page)).toHaveCount(1);
    await find.press('Escape');
    await expect(cards(page)).toHaveCount(9);
  });

  test('the sort changes the order and keeps the rows', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const order = () => cards(page).getByRole('heading').allTextContents();
    expect((await order())[0]).toBe('Swift 1.5 IQ3_S');
    await page.getByRole('combobox', { name: 'Sort order' }).click();
    await page.getByRole('option', { name: 'Sorted by size' }).click();
    await expect(cards(page).first().getByRole('heading')).toHaveText('Ember Flash');
    expect((await order()).slice(0, 2)).toEqual(['Ember Flash', 'Swift 1.5 IQ3_S']);
    await page.getByRole('combobox', { name: 'Sort order' }).click();
    await page.getByRole('option', { name: 'Sorted by name' }).click();
    await expect(cards(page).first().getByRole('heading')).toHaveText('Aster 35B-A3B');
    expect((await order())[1]).toBe('Borealis 27B');
    expect(await order()).toHaveLength(9);
  });

  test('150 models draw and filter within the budget', async ({ page }) => {
    await open(page, 'scenario=many-models&lang=en');
    await expect(cards(page)).toHaveCount(150);
    const timing = await page.evaluate(async () => {
      const frame = () => new Promise<void>((resolve) => { requestAnimationFrame(() => { resolve(); }); });
      const input = document.querySelector<HTMLInputElement>('input[role="searchbox"]');
      if (input === null) throw new Error('the search field');
      const shown = () => document.querySelectorAll('main ul > li').length;
      // From the keystroke until the list shows what it should: the time a person waits.
      const type = async (text: string, done: () => boolean): Promise<number> => {
        const started = performance.now();
        // React tracks the value itself: the native setter is what a keystroke goes through.
        // eslint-disable-next-line @typescript-eslint/unbound-method
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
        setter?.call(input, text);
        input.dispatchEvent(new Event('input', { bubbles: true }));
        while (!done() && performance.now() - started < 3000) await frame();
        await frame();
        return performance.now() - started;
      };
      // Best of three: one slow frame of a loaded machine is not the time a person waits.
      let narrow = Infinity;
      let back = Infinity;
      let narrowed = 0;
      for (let round = 0; round < 3; round += 1) {
        narrow = Math.min(narrow, await type('aster', () => shown() > 0 && shown() < 150));
        narrowed = shown();
        back = Math.min(back, await type('', () => shown() === 150));
      }
      return { narrow, back, narrowed, count: shown() };
    });
    expect(timing.narrowed).toBeGreaterThan(0);
    expect(timing.narrowed).toBeLessThan(40);
    expect(timing.count).toBe(150);
    expect(timing.narrow).toBeLessThan(100);
    expect(timing.back).toBeLessThan(100);
  });
});

test.describe('loading a model', () => {
  test('Load sends the start to the daemon and the row shows the load as it goes', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await card(page, 'Borealis 27B').getByRole('button', { name: /^Switch/ }).click();
    await expect.poll(() => calls(page)).toContain('dispatch control');
    await expect(card(page, 'Borealis 27B')).toContainText('Loading');
    await expect(card(page, 'Aster 35B-A3B').getByRole('button', { name: /^Switch/ })).toBeVisible();
    await expect(card(page, 'Borealis 27B')).toContainText('Ready', { timeout: 6000 });
  });

  test('a refusal shows its words in a toast that stays, and the button is back', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await refuseDispatch(page, 'The GPU is lent to a render job. Take it back first.');
    const button = card(page, 'Borealis 27B').getByRole('button', { name: /^Switch/ });
    await button.click();
    await expect(alerts(page)).toHaveCount(1);
    await expect(alerts(page).first()).toContainText('Borealis 27B could not be loaded');
    await expect(alerts(page).first()).toContainText('The GPU is lent to a render job. Take it back first.');
    await expect(button).toBeEnabled();
    await settled(page);
    await page.screenshot({ path: shotPath('models', 'models', 'refused-dark-en') });
  });

  test('a job that fails says the same, and a refusal with no words says so', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as {
        dispatch: (action: unknown) => Promise<string>;
        productSnapshot: () => Promise<{ jobs: unknown[] }>;
        push: (event: unknown) => void;
      };
      api.dispatch = async () => {
        const snapshot = await api.productSnapshot();
        const job = {
          id: 'job-failed',
          label: 'Control',
          stage: 'complete',
          status: 'failed',
          progress: null,
          downloaded_bytes: 0,
          total_bytes: null,
          message: '',
          log_path: '~/logs/job.log',
          error: null,
          result: null,
          setup: null,
        };
        api.push({ kind: 'product', snapshot: { ...snapshot, jobs: [...snapshot.jobs, job] } });
        return 'job-failed';
      };
    });
    await card(page, 'Borealis 27B').getByRole('button', { name: /^Switch/ }).click();
    await expect(alerts(page).first()).toContainText('The background service gave no reason.');
  });

  test('a card that is loading is busy, and the buttons of the other rows stay usable', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
      api.dispatch = () => new Promise<string>(() => undefined);
    });
    const button = card(page, 'Borealis 27B').getByRole('button', { name: /^Switch/ });
    await button.click();
    await expect(button).toHaveAttribute('aria-busy', 'true');
    await expect(card(page, 'Dune Scout 17B-16E').getByRole('button', { name: /^Switch/ })).not.toHaveAttribute('aria-busy', 'true');
  });
});

test.describe('add a model', () => {
  test('a vLLM release registers its model ID without asking for weights on disk', async ({ page }) => {
    await open(page, 'scenario=notel&lang=en');
    await page.getByRole('button', { name: 'Add model' }).click();
    const panel = page.getByRole('dialog', { name: 'Add a model' });
    await panel.getByRole('searchbox').fill('lfm3');
    await panel.getByRole('button', { name: 'LFM3 1.7B', exact: true }).click();
    await panel.getByRole('button', { name: 'Add model' }).click();
    await expect(panel.getByRole('textbox', { name: 'Name' })).toHaveValue('LFM3 1.7B');
    await expect(panel.getByRole('textbox', { name: 'Hugging Face model ID' })).toHaveValue('LiquidAI/LFM3-1.7B');
    await expect(panel.getByRole('button', { name: 'Choose folder' })).toHaveCount(0);
    await panel.getByRole('button', { name: 'Add model' }).click();
    await expect(panel).toBeHidden();
    expect(await calls(page)).toContain('dispatch register_model');
    expect(await calls(page)).not.toContain('dispatch download_model');
  });

  test('another vLLM model ID can be registered but URLs and local paths cannot', async ({ page }) => {
    await open(page, 'scenario=notel&lang=en');
    await page.getByRole('button', { name: 'Add model' }).click();
    const panel = page.getByRole('dialog', { name: 'Add a model' });
    for (const other of ['../local-model', 'https://example.org/example-org/Supported-Chat', 'chat']) {
      await panel.getByRole('searchbox').fill(other);
      await expect(panel.getByRole('button', { name: /by ID for vLLM/ })).toHaveCount(0);
    }
    await panel.getByRole('searchbox').fill('example-org/Supported-Chat');
    await panel.getByRole('button', { name: 'Add example-org/Supported-Chat by ID for vLLM' }).click();
    await expect(panel.getByRole('textbox', { name: 'Hugging Face model ID' })).toHaveValue('example-org/Supported-Chat');
    await panel.getByRole('button', { name: 'Add model' }).click();
    await expect(panel).toBeHidden();
    expect(await calls(page)).toContain('dispatch register_model');
  });

  test('the panel asks for a name and a path, says what is missing, and sends nothing until they are there', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Add model' }).click();
    const panel = page.getByRole('dialog', { name: 'Add a model' });
    await panel.getByRole('button', { name: 'File on this PC' }).click();
    await expect(panel).toBeVisible();
    await expect(panel.getByRole('combobox', { name: 'Engine' })).toContainText('llama.cpp');

    await panel.getByRole('button', { name: 'Add model' }).click();
    await expect(panel.getByText('Choose the file or folder of the model.')).toBeVisible();
    await expect(panel.getByText('Give the model a name.')).toBeVisible();
    expect(await calls(page)).not.toContain('dispatch register_model');
    await expect(panel.getByRole('textbox', { name: /Model file or folder/ })).toHaveAttribute('aria-invalid', 'true');
    await settled(page);
    await page.screenshot({ path: shotPath('models', 'models', 'add-errors-dark-en') });

    await panel.getByRole('textbox', { name: 'Name' }).fill('My test model');
    await panel.getByRole('textbox', { name: /Model file or folder/ }).fill('~/models/my-test-model.gguf');
    await panel.getByRole('textbox', { name: /Memory \(context\)/ }).fill('0');
    await panel.getByRole('button', { name: 'Add model' }).click();
    await expect(panel.getByText('Enter a whole number above zero.')).toBeVisible();
    expect(await calls(page)).not.toContain('dispatch register_model');

    await panel.getByRole('textbox', { name: /Memory \(context\)/ }).fill('65536');
    await panel.getByRole('button', { name: 'Add model' }).click();
    await expect(panel).toBeHidden();
    expect(await calls(page)).toContain('dispatch register_model');
    await expect(toasts(page).first()).toContainText('My test model was added');
  });

  test('the picker fills the path, suggests the name the card will get and the engine that reads the file', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Add model' }).click();
    const panel = page.getByRole('dialog', { name: 'Add a model' });
    await panel.getByRole('button', { name: 'File on this PC' }).click();
    await panel.getByRole('button', { name: 'Choose file' }).click();
    await expect(panel.getByRole('textbox', { name: /Model file or folder/ })).toHaveValue('~/models/picked-model/picked-model-q4.gguf');
    // The name the card gets (the library's proposal), not the file's own name.
    await expect(panel.getByRole('textbox', { name: 'Name' })).toHaveValue('picked-model');
    expect(await calls(page)).toContain('pickPath file');
    expect(await calls(page)).toContain('modelName');
    await panel.getByRole('button', { name: 'Choose folder' }).click();
    await expect(panel.getByRole('textbox', { name: /Model file or folder/ })).toHaveValue('~/models/picked-model');
    await expect(panel.getByRole('textbox', { name: 'Name' })).toHaveValue('picked-model');
  });

  test('a path the service refuses stays in the panel with its words', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Add model' }).click();
    const panel = page.getByRole('dialog', { name: 'Add a model' });
    await panel.getByRole('button', { name: 'File on this PC' }).click();
    await panel.getByRole('textbox', { name: /Model file or folder/ }).fill('~/models/not-there.gguf');
    await panel.getByRole('textbox', { name: 'Name' }).fill('Not there');
    await refuseDispatch(page, 'The model file does not exist.');
    await panel.getByRole('button', { name: 'Add model' }).click();
    await expect(panel.getByRole('alert')).toContainText('The model was not added: The model file does not exist.');
    await expect(panel).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('models', 'models', 'add-refused-dark-en') });
    expect(await seriousViolations(page)).toEqual([]);
  });

  test('a file that is already a card’s model is refused in the window’s language, naming that card', async ({ page }) => {
    await open(page, 'scenario=windows&lang=de');
    await page.getByRole('button', { name: 'Modell hinzufügen' }).click();
    const panel = page.getByRole('dialog', { name: 'Modell hinzufügen' });
    await panel.getByRole('button', { name: 'Datei auf diesem PC' }).click();
    await panel.getByRole('textbox', { name: /Modelldatei oder -ordner/ }).fill('~/models/Qwen3.5-2B-Q4_K_M.gguf');
    await panel.getByRole('textbox', { name: 'Name' }).fill('Noch einmal');
    await refuseNext(page, 'Qwen3.5-2B-Q4_K_M.gguf is already the model `qwen3-5-2b-q4-k-m`', 'job', undefined, {
      error_code: 'model_file_taken',
      model: 'qwen3-5-2b-q4-k-m',
    });
    await panel.getByRole('button', { name: 'Modell hinzufügen' }).click();
    const alert = panel.getByRole('alert');
    await expect(alert).toContainText('Diese Datei ist schon das Modell von „Qwen3.5-2B-Q4_K_M“.');
    await expect(alert).not.toContainText('already the model');
    // "open that card" is a way there, not only words.
    await alert.getByRole('button', { name: 'Diese Karte öffnen' }).click();
    await expect(panel).toBeHidden();
    await expect(page).toHaveURL(/models\/qwen3-5-2b-q4-k-m$/);
  });

  test('Escape closes it and the focus goes back to the button', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const opener = page.getByRole('button', { name: 'Add model' });
    await opener.click();
    await expect(page.getByRole('dialog', { name: 'Add a model' })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();
    await expect(opener).toBeFocused();
  });

  test('in German, and in the pseudo-locale, the panel fits its width', async ({ page }) => {
    for (const lang of ['de', 'xx'] as const) {
      await open(page, `scenario=ready&lang=${lang}`);
      await page.getByRole('main').locator('button:has(svg.lucide-plus)').click();
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('models', 'models', `add-dark-${lang}`) });
      await page.keyboard.press('Escape');
    }
  });
});

test.describe('the states', () => {
  test('no models: the empty state leads to adding one or to the setup', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await expect(page.getByRole('heading', { name: 'No models yet' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Add model' })).toHaveCount(1);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('models', 'models', 'empty-dark-en') });
    await page.getByRole('button', { name: 'Start the setup' }).click();
    expect(await hash(page)).toBe('#/wizard');
  });

  test('no daemon: the list says it arrives with the service, and the banner says why', async ({ page }) => {
    await open(page, 'scenario=daemon-gone&lang=en');
    await expect(page.getByText('The list arrives when the background service answers.')).toBeVisible();
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('models', 'models', 'daemon-gone-dark-en') });
  });

  test('while the GPU is lent and none of the daemon\'s models is loaded, no card says it is lent, and every model can still be asked for', async ({ page }) => {
    // LB2: the model the daemon's record names is not on the card; `lease-borrower-models.spec.ts` pins the rest.
    await open(page, 'scenario=borrower&lang=en');
    await expect(card(page, 'Aster 35B-A3B')).not.toContainText('GPU lent');
    await expect(card(page, 'Aster 35B-A3B').getByRole('button', { name: /^Load/ })).toBeEnabled();
    await expect(card(page, 'Borealis 27B').getByRole('button', { name: /^Load/ })).toBeEnabled();
  });

  test('a model that failed to start offers to try again', async ({ page }) => {
    await open(page, 'scenario=failed&lang=en');
    await expect(card(page, 'Aster 35B-A3B').getByRole('button', { name: /^Try again/ })).toBeVisible();
    // the failed model, the engine that is missing, the one too big, and the one whose file is not here
    await expect(page.getByRole('tab', { name: /Needs attention/ })).toContainText('4');
  });

  test('while a model loads the card says so', async ({ page }) => {
    await open(page, 'scenario=loading&lang=en');
    await expect(card(page, 'Aster 35B-A3B')).toContainText('Loading');
  });

  test('every scenario draws the page without a problem', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    for (const scenario of ['loading', 'restoring', 'sleeping', 'lease', 'failed', 'notel', 'stopped-by-user', 'many-models']) {
      await open(page, `scenario=${scenario}&lang=en`);
      await settled(page);
      expect(await overflow(page), scenario).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('models', 'models', `${scenario}-dark-en`) });
    }
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('reduced motion: the loading glyph stands still, and turns when motion is allowed', async ({ page }) => {
    const turning = () => card(page, 'Aster 35B-A3B').evaluate((element) => element.getAnimations({ subtree: true }).length);
    await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' });
    await page.goto('/?scenario=loading&lang=en&theme=dark#/models');
    await ready(page);
    expect(await turning()).toBe(0);
    await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'no-preference' });
    await expect.poll(turning).toBeGreaterThan(0);
  });
});
