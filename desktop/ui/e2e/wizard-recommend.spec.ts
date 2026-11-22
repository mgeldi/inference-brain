import { expect, test, type Locator, type Page } from '@playwright/test';

import { THEMES } from '../src/api/fixtureOptions.ts';
import { PAIR_SCENARIOS } from '../src/api/fixturePairs.ts';
import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The recommendation step of the setup wizard, read-only. The fixture serves the library's
// lists for a few machines (`?pairs=`, `fixturePairs.ts`); the step words them and shows the top pair, the
// alternatives with their roles, the pair that is set up by hand, and what was left out. The button that
// sets a pair up by itself is the shell's (`?pairsetup=`, `fixturePairSetup.ts`; the chain is in
// `wizard-recommend-setup.spec.ts`), and `?pairsetup=off` is a build that has none. Screenshots go to
// target/desktop-shots/z3b/recommend-<name>.png:
//   recommend-{en,de}-1280x800           the 32 GB card, dark; `-light` beside each; `-1280x1200` shows the whole list and the notes
//   (the strata, nocard and none shots are 1280 x 1200 too)
//   recommend-en-800x520, recommend-xx-1280x800
//   recommend-{nocard,none,strata}-{en,de}, and `-light`; recommend-measured-en, recommend-coding-en
//   recommend-running-en                 the step seen on a PC where another model already runs

type Theme = (typeof THEMES)[number];
type Lang = 'en' | 'de' | 'xx';

interface Fixture {
  productSnapshot(): Promise<{ runtimes: { id: string; backend: string; version: string }[]; catalog: { models: { key: string }[] } }>;
  dispatch(action: unknown): Promise<string>;
}

const footer = (page: Page): Locator => page.locator('footer');
const primary = (page: Page): Locator => footer(page).getByRole('button').last();
const back = (page: Page): Locator => footer(page).getByRole('button').first();
const heading = (page: Page): Locator => page.getByRole('heading', { level: 1 });
const rail = (page: Page): Locator => page.getByRole('navigation', { name: /Setup steps|Schritte der Einrichtung/ });
const group = (page: Page, lang: Lang = 'en'): Locator => page.getByRole('radiogroup', { name: lang === 'de' ? 'Empfohlene Modelle' : 'Recommended models' });
const cards = (page: Page, lang: Lang = 'en'): Locator => group(page, lang).getByRole('radio');
const tags = (page: Page, lang: Lang = 'en'): Locator => group(page, lang).locator('[data-role]');
const purposes = (page: Page, lang: Lang = 'en'): Locator => page.getByRole('radiogroup', { name: lang === 'de' ? 'Vor allem für' : 'Mostly for' });

/** Which step is shown, from the one item of the steps that is the current one. */
function stepNumber(page: Page): Promise<number> {
  return page.evaluate(() => {
    const item = document.querySelector('[aria-current="step"]')?.closest('li');
    return item?.parentElement === null || item === null || item === undefined ? 0 : [...item.parentElement.children].indexOf(item) + 1;
  });
}

/** The recommendation step on an empty machine: the window opens on it; where the library has none (`pairs=off`, `pairs=none`) it opens on the check and "Continue" leads there. */
async function open(page: Page, query = '', theme: Theme = 'dark', lang: Lang = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?scenario=empty&lang=${lang}&theme=${theme}${query === '' ? '' : `&${query}`}#/wizard`);
  await ready(page);
  await expect(heading(page)).toBeVisible();
  await expect.poll(() => stepNumber(page)).toBeGreaterThan(0);
  if ((await stepNumber(page)) === 1) await primary(page).click();
  await expect.poll(() => stepNumber(page)).toBe(2);
  if (lang !== 'xx') await expect(heading(page)).toHaveText(lang === 'de' ? 'Empfehlung für diesen PC' : 'Recommended for this PC');
}

/** The state a shot is taken in: calm, from the top of the step. */
async function calm(page: Page): Promise<void> {
  await page.evaluate(() => {
    for (const element of document.querySelectorAll('main *')) element.scrollTop = 0;
  });
  await settled(page);
}

/** A review screenshot of the step at `size`, then back to the size the test had. */
async function shot(page: Page, name: string, size?: { width: number; height: number }): Promise<void> {
  const before = page.viewportSize();
  if (size !== undefined) await page.setViewportSize(size);
  await calm(page);
  await page.screenshot({ path: shotPath('z3b', 'recommend', name) });
  if (before !== null && size !== undefined) await page.setViewportSize(before);
}

const fact = (card: Locator, key: string): Locator => card.locator(`[data-fact="${key}"]`);

test.describe('the recommendation comes after the check', () => {
  test('the window opens on it: no counter, with seven steps in the list', async ({ page }) => {
    await page.goto('/?scenario=empty&lang=en&theme=dark#/wizard');
    await ready(page);
    await expect(page.locator('ol:has([aria-current="step"]) > li')).toHaveCount(7);
    await expect.poll(() => stepNumber(page)).toBe(2);
    await expect(footer(page)).not.toContainText('Step 2 of 7');
    await expect(rail(page).getByText('Only with ‘Choose manually’')).toHaveCount(3);
    await expect(heading(page)).toHaveText('Recommended for this PC');
    await expect(rail(page).getByText('Recommendation', { exact: true })).toBeVisible();
    await expect(rail(page).getByText('Model and engine together')).toBeVisible();
    // The first step is a finished one: it can be gone back to, from the rail and from the line about this PC.
    await expect(rail(page).getByRole('button')).toHaveCount(1);
  });

  test('says this PC in one line above the choice, and "PC details" leads to the check', async ({ page }) => {
    await open(page);
    const line = page.locator('[data-pc-line]');
    await expect(line).toContainText('This PC');
    await expect(line).toContainText('GeForce RTX 5090');
    await expect(line).toContainText('of memory');
    await line.getByRole('button', { name: 'PC details' }).click();
    await expect.poll(() => stepNumber(page)).toBe(1);
    await expect(heading(page)).toHaveText('A look at this PC');
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(2);
  });

  test('opens on the check where the library has no recommendation to show', async ({ page }) => {
    await page.goto('/?scenario=empty&lang=en&theme=dark&pairs=none#/wizard');
    await ready(page);
    await expect.poll(() => stepNumber(page)).toBe(1);
    await expect(heading(page)).toHaveText('A look at this PC');
  });

  test('"Choose manually" leads into the engine step, and Back from there returns to the recommendation', async ({ page }) => {
    await open(page);
    await footer(page).getByRole('button', { name: 'Choose manually' }).click();
    await expect.poll(() => stepNumber(page)).toBe(3);
    await expect(heading(page)).toHaveText('Choose an engine');
    await expect(footer(page)).toContainText('Step 3 of 7');
    await back(page).click();
    await expect.poll(() => stepNumber(page)).toBe(2);
    await expect(heading(page)).toHaveText('Recommended for this PC');
    // Back from the recommendation is the check.
    await back(page).click();
    await expect.poll(() => stepNumber(page)).toBe(1);
  });

  for (const lang of ['en', 'de'] as const) {
    test(`"None of these" is the last choice and turns the button into the way to the engines (${lang})`, async ({ page }) => {
      await open(page, '', 'dark', lang);
      const own = cards(page, lang).last();
      await expect(own).toContainText(lang === 'de' ? 'Keins davon – ich richte es selbst ein' : 'None of these – I’ll set it up myself');
      await own.click();
      await expect(own).toBeChecked();
      await expect(primary(page)).toHaveText(lang === 'de' ? 'Weiter zu Engines' : 'Continue to engines');
      await expect(primary(page)).toBeEnabled();
      // The way is one: the button leads where "Choose manually" leads.
      await expect(footer(page).getByRole('button')).toHaveCount(2);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await primary(page).click();
      await expect.poll(() => stepNumber(page)).toBe(3);
      await expect(heading(page)).toHaveText(lang === 'de' ? 'Engine wählen' : 'Choose an engine');
    });
  }

  test('the primary button sets the chosen pair up, and "Choose manually" is the way beside it', async ({ page }) => {
    await open(page);
    await expect(primary(page)).toHaveText('Set up and start');
    await expect(primary(page)).toBeEnabled();
    await expect(page.locator('#wizard-reason')).toHaveCount(0);
    await expect(footer(page).getByRole('button')).toHaveCount(3);
    await expect(footer(page).getByRole('button').nth(1)).toHaveText('Choose manually');
  });

  test('the primary button is off, with its reason, in a build that cannot set a pair up by itself', async ({ page }) => {
    await open(page, 'pairsetup=off');
    await expect(primary(page)).toHaveText('Set up and start');
    await expect(primary(page)).toBeDisabled();
    await expect(page.locator('#wizard-reason')).toHaveText('Setting up by itself is not available in this build yet.');
    await expect(primary(page)).toHaveAttribute('aria-describedby', 'wizard-reason');
    await expect(footer(page).getByRole('button')).toHaveCount(3);
    await expect(footer(page).getByRole('button').nth(1)).toHaveText('Choose manually');
  });
});

for (const lang of ['en', 'de'] as const) {
  const words = {
    en: {
      tags: ['Recommended', 'Faster', 'Smaller download', 'Also a good fit'],
      facts: {
        answers: 'Very strong',
        speed: '118.7 tokens/s · measured on one 31.8 GB graphics card and 93.6 GB of system memory, build 0.1.57 · cuda13',
        memory: '32K tokens',
        runsOn: '29.9 GB graphics card · 49.2 GB system memory',
        download: '78.8 GB',
        images: 'Reads images (Vision) · picture reader 865.5 MB, in the download',
        engine: 'Strata · installs by itself',
        licence: 'The provider’s own licence',
        why: 'The best answers at a comfortable speed that fit this PC.',
      },
      compact: 'Strong · Fast · 32K tokens · 16.5 GB',
      basis: 'Where a speed was measured on the same hardware, the measurement counts instead of the estimate.',
    },
    de: {
      tags: ['Empfohlen', 'Schneller', 'Kleinerer Download', 'Passt auch gut'],
      facts: {
        answers: 'Sehr stark',
        speed: '118,7 Tokens/s · Messung: eine Grafikkarte mit 31,8 GB und 93,6 GB Arbeitsspeicher, Build 0.1.57 · cuda13',
        memory: '32K Tokens',
        runsOn: '29,9 GB Grafikkarte · 49,2 GB Arbeitsspeicher',
        download: '78,8 GB',
        images: 'Liest Bilder (Vision) · Bildleser 865,5 MB, im Download',
        engine: 'Strata · installiert sich selbst',
        licence: 'Eigene Lizenz des Anbieters',
        why: 'Die besten Antworten bei angenehmem Tempo, die auf diesen PC passen.',
      },
      compact: 'Stark · Schnell · 32K Tokens · 16,5 GB',
      basis: 'Wo auf gleicher Hardware ein Tempo gemessen wurde, zählt die Messung statt der Schätzung.',
    },
  } as const;

  test.describe(`the demo PC (RTX 5090, 32 GB, 94 GiB), in ${lang}`, () => {
    test('shows the top pair with its facts and three alternatives, each with its role', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, '', 'dark', lang);
      const expected = words[lang];
      // The top, three alternatives, and "None of these" last.
      await expect(cards(page, lang)).toHaveCount(5);
      await expect(tags(page, lang)).toHaveText(expected.tags);
      const top = cards(page, lang).first();
      await expect(top).toBeChecked();
      await expect(top).toContainText('Swift 1.5 IQ3_S');
      await expect(top).toContainText('ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF · IQ3_S');
      for (const [key, value] of Object.entries(expected.facts)) await expect(fact(top, key), key).toContainText(value);
      await expect(fact(top, 'download')).not.toContainText('Mbit/s');
      // The bar places the model in the card, in words.
      await expect.poll(async () => ((await top.getByRole('img').getAttribute('aria-label')) ?? '').replaceAll('\u00a0', ' ')).toBe(expected.facts.runsOn);
      // Only the chosen card shows its facts; the others show one line.
      await expect(page.locator('[data-fact]').first()).toBeVisible();
      await expect(group(page, lang).locator('[data-fact="answers"]')).toHaveCount(1);
      await expect(cards(page, lang).nth(1)).toContainText(expected.compact);
      await expect(page.locator('[data-note="basis"]')).toContainText(expected.basis);
      // Nothing of the list was left out on this PC: no note says so.
      await expect(page.locator('[data-note="left-out"]')).toHaveCount(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('expands an alternative when it is chosen, and the top shrinks to its line', async ({ page }) => {
      await open(page, '', 'dark', lang);
      const second = cards(page, lang).nth(1);
      await second.click();
      await expect(second).toBeChecked();
      await expect(fact(second, 'memory')).toContainText(lang === 'de' ? '32K Tokens' : '32K tokens');
      await expect(group(page, lang).locator('[data-fact="answers"]')).toHaveCount(1);
      await expect(fact(cards(page, lang).first(), 'answers')).toHaveCount(0);
      // The line "why" belongs to the top only.
      await expect(fact(second, 'why')).toHaveCount(0);
    });

  test('shows the caution of the top pair beside its card, with the figures of the native run, and the card stays selectable', async ({ page }) => {
    await open(page, 'pairs=strata', 'dark', lang);
    const caution = page.locator('[data-caution="commit_tight"]');
    await expect(caution).toHaveCount(1);
    await expect(caution).toContainText(lang === 'de' ? 'Das Modell braucht etwa 77 GB davon und vom Arbeitsspeicher zusammen, bereitstellen kann Windows gerade 74 GB' : 'The model needs about 77 GB of it and of the system memory together, and Windows can provide 74 GB right now');
    await expect(caution).toContainText(lang === 'de' ? 'automatisch verwalten' : 'automatically manage');
    await expect(cards(page, lang).first()).toBeChecked();
    await expect(primary(page)).toBeEnabled();
    // The pair of another engine can be chosen instead, and the button follows.
    const section = page.getByRole('region', { name: lang === 'de' ? 'Weitere Engines' : 'Other engines' });
    const grouped = section.getByRole('radio');
    await grouped.last().click();
    await expect(grouped.last()).toBeChecked();
    await expect(primary(page)).toBeEnabled();
    // A folded card warns of nothing: the caution leaves with the choice and comes back with it.
    await expect(caution).toHaveCount(0);
    await cards(page, lang).first().click();
    await expect(caution).toHaveCount(1);
    await expect(cards(page, lang).first()).toHaveAttribute('aria-describedby', /.+/);
  });
  });
}

test.describe('the purpose', () => {
  test('is Everyday use at first; Coding shows its own top, and choosing again resets the choice to the top', async ({ page }) => {
    await open(page);
    await expect(purposes(page).getByRole('radio', { name: 'Everyday use' })).toBeChecked();
    await expect(cards(page).first()).toContainText('Swift 1.5 IQ3_S');
    await cards(page).nth(2).click();
    await expect(cards(page).nth(2)).toBeChecked();
    await purposes(page).getByRole('radio', { name: 'Coding' }).click();
    await expect(cards(page).first()).toContainText('Swift 1.5 IQ3_S');
    await expect(cards(page).first()).toBeChecked();
    await expect(tags(page)).toHaveText(['Recommended', 'Faster', 'Smaller download', 'Also a good fit']);
    await expect(cards(page).nth(3)).toContainText('Qwen3.5 9B');
    await shot(page, 'coding-en');
    // Nothing stores it: the first step and back again shows Everyday use.
    await purposes(page).getByRole('radio', { name: 'Everyday use' }).click();
    await expect(cards(page).first()).toContainText('Swift 1.5 IQ3_S');
  });
});

test.describe('other machines', () => {
  test('without a graphics card read the list is judged on the processor, and the note says so', async ({ page }) => {
    await open(page, 'pairs=nocard');
    await expect(page.getByText(/^No graphics card found: models run on the processor/)).toBeVisible();
    await expect(
      page.getByText(/A graphics unit built into the processor is not counted/),
    ).toBeVisible();
    const top = cards(page).first();
    await expect(top).toContainText('Qwen3.5 4B');
    await expect(fact(top, 'runsOn')).toContainText('Processor · 5.2 GB of 16 GB system memory');
    await expect(fact(top, 'speed')).toContainText('Smooth · estimated');
    await expect(tags(page)).toHaveText(['Recommended', 'Faster', 'Also a good fit']);
    // A slow pair says so; it is never hidden behind a number.
    await expect(cards(page).nth(2)).toContainText('Slow');
  });

  test('the experts of a large model stay in system memory on a small card, and the list says where each pair runs', async ({ page }) => {
    await open(page, 'pairs=card8');
    const top = cards(page).first();
    await expect(top).toContainText('Qwen3 30B-A3B Instruct 2507');
    await expect(fact(top, 'runsOn')).toContainText('5.9 GB graphics card · 16.4 GB system memory');
    // A dense model that the card cannot hold runs on the processor, and says so; two more would answer too slowly.
    await expect(cards(page).nth(2)).toContainText('Qwen3 8B');
    await expect(cards(page).nth(2)).toContainText('Slow');
    await expect(page.locator('[data-note="left-out"]')).toHaveText(['1 model of the list needs more memory than this PC has. Under “Choose manually” it is listed with its engine, with a warning.', '2 models would answer too slowly here.']);
  });

  test('says nothing fits for want of memory, with the figures, and leaves "Choose manually" as the one way on', async ({ page }) => {
    await open(page, 'pairs=none');
    await expect(page.getByText('No model on the list fits this PC')).toBeVisible();
    await expect(page.getByText(/The smallest, Qwen3 0\.6B, needs about 2\.0\sGB of system memory; this PC has 1\.0\sGB for models\./)).toBeVisible();
    await expect(page.getByText('“Choose manually” adds a model file of your own or searches Hugging Face.')).toBeVisible();
    await expect(cards(page)).toHaveCount(0);
    await expect(footer(page).getByRole('button')).toHaveCount(2);
    await expect(primary(page)).toHaveText('Choose manually');
    await expect(primary(page)).toBeEnabled();
    // The other purpose is judged on its own: coding needs more than the smallest model.
    await purposes(page).getByRole('radio', { name: 'Coding' }).click();
    await expect(page.getByText(/The smallest, Qwen3.5 4B, needs about 3\.9\sGB/)).toBeVisible();
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(3);
  });

  test('says nothing fits for want of disk space', async ({ page }) => {
    await open(page, 'pairs=disk');
    await expect(page.getByText('No model on the list fits this PC')).toBeVisible();
    await expect(page.getByText(/Not enough free disk space: Qwen3 30B-A3B Instruct 2507 needs 18\.3\sGB, 1\.2\sGB are free\./)).toBeVisible();
    await expect(primary(page)).toHaveText('Choose manually');
  });

  test('a library with no recommendation says the build has none for this purpose', async ({ page }) => {
    await open(page, 'pairs=off');
    await expect(page.getByText('This build has no recommendation for this purpose.')).toBeVisible();
    await expect(cards(page)).toHaveCount(0);
    await expect(primary(page)).toHaveText('Choose manually');
  });

  test('lists a pair that needs preparing as set up by hand, with no button and not among the choices', async ({ page }) => {
    await open(page, 'pairs=strata');
    const manual = page.locator('[data-manual]');
    await expect(manual).toHaveCount(1);
    await expect(manual).toContainText('Example MoE · Strata');
    await expect(manual).toContainText('Set up by hand');
    await expect(manual).toContainText('Strata needs the model prepared for it first; Inference Brain cannot do that by itself yet. “Choose manually” leads there.');
    await expect(manual.getByRole('button')).toHaveCount(0);
    await expect(manual.getByRole('radio')).toHaveCount(0);
    await expect(page.getByRole('heading', { level: 2, name: 'Also possible, set up by hand' })).toBeVisible();
    await expect(cards(page)).toHaveCount(5); // four pairs and "None of these"
  });

  test('lists the other engines below, each with its models, and choosing one of them chooses it for the button', async ({ page }) => {
    await open(page, 'pairs=strata');
    const section = page.getByRole('region', { name: 'Other engines' });
    await expect(section.getByRole('heading', { level: 3 })).toHaveText([/^llama\.cpp/]);
    // Strata owns the top pair above: everything it lists is shown there already, so it has no group of its own.
    // llama.cpp's best pairs are shown above as well; its group lists the one the list does not: gpt-oss 120B.
    const grouped = section.getByRole('radiogroup', { name: 'Models for llama.cpp' }).getByRole('radio');
    await expect(grouped).toHaveCount(1);
    await expect(grouped.first()).toContainText('gpt-oss 120B');
    await expect(cards(page).first()).toBeChecked();
    await grouped.last().click();
    await expect(grouped.last()).toBeChecked();
    await expect(cards(page).first()).not.toBeChecked();
    await expect(primary(page)).toBeEnabled();
  });

  test('shows no section by engine when the lists have only one engine', async ({ page }) => {
    await open(page, 'pairs=nocard');
    await expect(page.getByRole('region', { name: 'Other engines' })).toHaveCount(0);
  });

  test('shows a measured speed as the figure, with the machine and the build it was measured on', async ({ page }) => {
    await open(page, 'pairs=measured');
    const top = cards(page).first();
    await expect(fact(top, 'speed')).toContainText('118.7 tokens/s · measured on one 31.8 GB graphics card and 93.6 GB of system memory, build 0.1.55 · cuda13');
    await expect(page.locator('[data-note="basis"]')).toContainText('Where a speed was measured on the same hardware, the measurement counts instead of the estimate.');
    // The pairs that were not measured keep their estimate, marked as one.
    await expect(cards(page).nth(1)).toContainText('Fast');
    await top.click();
    await expect(fact(cards(page).nth(0), 'speed')).not.toContainText('estimated');
  });
});

test.describe('an engine that would run on the processor of a PC with a card', () => {
  test('is cautioned about under the engine of the chosen pair, with the reason of the plan', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=empty&lang=en&theme=dark#/wizard');
    await ready(page);
    // The product reads no card (the fixture's plan for llama.cpp is then the processor build) while the library judged the list on a card.
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as {
        productSnapshot(): Promise<{ hardware: { gpu: unknown[] } }>;
        push(event: unknown): void;
      };
      const snapshot = await api.productSnapshot();
      api.push({ kind: 'product', snapshot: { ...snapshot, hardware: { ...snapshot.hardware, gpu: [] } } });
    });
    await expect.poll(() => stepNumber(page)).toBe(2);
    // The top pair is Strata's, which this caution does not touch; the pair of llama.cpp beside it carries the caution.
    await cards(page).nth(1).click();
    await expect(fact(cards(page).nth(1), 'engine')).toContainText('llama.cpp · installs by itself · Uses the processor: CPU, because no graphics card was found.');
    // The list is not re-ranked for it: the same pairs, in the same order.
    await expect(cards(page).first()).toContainText('Swift 1.5 IQ3_S');
  });
});

test.describe('a PC that already has an engine', () => {
  test('resumes at the recommendation, and at the model when the library has nothing to recommend', async ({ page }) => {
    await page.goto('/?scenario=empty&lang=en&theme=dark#/wizard');
    await ready(page);
    await page.evaluate(() => {
      window.location.hash = '#/models';
    });
    await expect(heading(page)).toBeVisible();
    await page.evaluate(() =>
      (Reflect.get(window, 'ibFixture') as Fixture).dispatch({
        action: 'adopt_runtime',
        registration: { id: 'llama-cpp-b1', backend: 'llama-cpp', label: 'llama.cpp', version: 'b1', program: '/usr/bin/llama-server', runtime_dir: null, ownership: 'adopted', source: null, integrity: null, previous: [] },
      }),
    );
    await expect.poll(async () => (await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot())).runtimes.length).toBe(1);
    await page.evaluate(() => {
      window.location.hash = '#/wizard';
    });
    await expect.poll(() => stepNumber(page)).toBe(2);
    await expect(heading(page)).toHaveText('Recommended for this PC');
    // The engine is installed: the card of a pair that runs on it says which version.
    await cards(page).nth(1).click();
    await expect(fact(cards(page).nth(1), 'engine')).toContainText('llama.cpp b1 · installed');
    // The check and nothing else is a finished step before the recommendation; the engine step comes after.
    await expect(rail(page).getByRole('button')).toHaveCount(1);
  });

  test('with no recommendation to resume at, a window that opens with an engine and no model starts at the model', async ({ page }) => {
    await page.goto('/?scenario=empty&lang=en&theme=dark&pairs=off#/wizard');
    await ready(page);
    await page.evaluate(() => {
      window.location.hash = '#/models';
    });
    await expect(heading(page)).toBeVisible();
    await page.evaluate(() =>
      (Reflect.get(window, 'ibFixture') as Fixture).dispatch({
        action: 'adopt_runtime',
        registration: { id: 'llama-cpp-b1', backend: 'llama-cpp', label: 'llama.cpp', version: 'b1', program: '/usr/bin/llama-server', runtime_dir: null, ownership: 'adopted', source: null, integrity: null, previous: [] },
      }),
    );
    await expect.poll(async () => (await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot())).runtimes.length).toBe(1);
    await page.evaluate(() => {
      window.location.hash = '#/wizard';
    });
    await expect.poll(() => stepNumber(page)).toBe(4);
    await expect(heading(page)).toHaveText('Choose a model');
  });

  test('seen on a PC where another model already runs, it names the installed engine and starts nothing', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.goto('/?scenario=ready&lang=en&theme=dark#/wizard');
    await ready(page);
    await expect.poll(() => stepNumber(page)).toBe(7);
    await rail(page).getByRole('button', { name: /Recommendation/ }).click();
    await expect.poll(() => stepNumber(page)).toBe(2);
    await expect(fact(cards(page).first(), 'engine')).toContainText(/^Engine\s*Strata 0\.1\.57 · installed$/);
    await expect(primary(page)).toBeEnabled();
    await shot(page, 'running-en');
  });
});

for (const scenario of PAIR_SCENARIOS) {
  test.describe(`${scenario}: fits the window, in every language and both themes, and is clean`, () => {
    for (const theme of THEMES) {
      for (const lang of ['en', 'de', 'xx'] as const) {
        test(`${theme} ${lang}`, async ({ page, baseURL }) => {
          const seen = await watch(page, baseURL ?? '');
          await open(page, `pairs=${scenario}`, theme, lang);
          await calm(page);
          expect(await overflow(page), 'at 1440 x 900').toBeLessThanOrEqual(0);
          expect(await seriousViolations(page), scenario).toEqual([]);
          const suffix = theme === 'light' ? '-light' : '';
          if (scenario === 'card32') {
            await shot(page, `${lang}-1280x800${suffix}`, { width: 1280, height: 800 });
            // The whole step in one picture: the list scrolls inside the window, so the window is made tall.
            if (lang !== 'xx') await shot(page, `${lang}-1280x1200${suffix}`, { width: 1280, height: 1200 });
          } else if (scenario === 'nocard' || scenario === 'none' || scenario === 'strata') {
            if (lang !== 'xx') await shot(page, `${scenario}-${lang}${suffix}`, { width: 1280, height: 1200 });
          } else if (scenario === 'measured' && lang === 'en' && theme === 'dark') {
            await shot(page, 'measured-en', { width: 1280, height: 800 });
          }
          await page.setViewportSize({ width: 800, height: 520 });
          await settled(page);
          expect(await overflow(page), 'at 800 x 520').toBeLessThanOrEqual(0);
          if (scenario === 'card32' && lang === 'en' && theme === 'dark') await shot(page, 'en-800x520');
          expect(await seriousViolations(page), `${scenario} small`).toEqual([]);
          expect(seen.problems).toEqual([]);
          expect(seen.foreign).toEqual([]);
        });
      }
    }
  });
}

test('the pseudo-locale at 1280 x 800 shows the whole step, none of it clipped', async ({ page }) => {
  await open(page, '', 'dark', 'xx');
  await shot(page, 'xx-1280x800', { width: 1280, height: 800 });
  expect(await overflow(page)).toBeLessThanOrEqual(0);
});
