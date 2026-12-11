import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The model page, Expert view: structure is asserted, screenshots go to
// target/desktop-shots/model-detail-expert/ for the visual protocol
// (`pnpm compare model-detail-expert ready dark --run model-detail-expert`):
// `model-detail-expert-<scene>-<theme>-<lang>.png` at 1440 x 900, `-small` (800 x 520), `-zoom200`.
// The scenes: `ready` is the Expert heading at the top of the window with raw arguments typed, as the
// mockup's default shot; `raw` is the bottom of the page (the raw arguments, the command, the probe);
// `full` is the whole page on a tall window; `findings` and `locked` are the states around.

type Theme = (typeof THEMES)[number];

const MODEL = 'aster-35b-a3b';
/** The preset the running model of the scenario runs with: the probe is asked under it. */
const PRESET = 'balanced';
const SHOT = 'model-detail-expert';
const RUN = 'model-detail-expert';
/** What the mockup types into the raw arguments: one that overrides the memory, one that has no field. */
const RAW = '--ctx-size 131072 --no-mmap';
/** The fixture's own switches: a complete typed profile on the scenario's model, and a finished probe. */
const FULL = 'profile=full&probe=done';

async function open(page: Page, query: string, theme: Theme = 'dark', key: string = MODEL): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}&mode=expert#/models/${key}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await rested(page);
  await expect(page.locator('#md-expert-head')).toBeVisible();
  // The page's entrance animations end first: a click that lands while the rows still move is lost.
  await settled(page);
}

async function rested(page: Page): Promise<void> {
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

const expertRegion = (page: Page): Locator => page.getByRole('region', { name: 'Expert', exact: true });
const profile = (page: Page): Locator => page.locator('#md-profile');
const probe = (page: Page): Locator => page.locator('#md-probe');
const findings = (page: Page): Locator => page.locator('#md-findings');
const raw = (page: Page): Locator => page.locator('#md-raw-field');
const bar = (page: Page): Locator => page.locator('#md-bar');
const applyButton = (page: Page): Locator => bar(page).getByRole('button').last();
const row = (page: Page, id: string): Locator => page.locator(`#md-x-${id}`);
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');

/** Types the raw arguments and waits for the preview that follows them. */
async function typeRaw(page: Page, text: string): Promise<void> {
  await raw(page).fill(text);
  await rested(page);
}

/** Sends everything the page dispatches to `window.sent`, so that a test reads the action as it went out. */
async function record(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'sent', sent);
    const original = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return original(action);
    };
  });
}

function sentActions(page: Page, kind: string): Promise<Record<string, unknown>[]> {
  return page.evaluate((wanted) => {
    const sent = Reflect.get(window, 'sent') as { action: string }[];
    return sent.filter((action) => action.action === wanted);
  }, kind);
}

/** Puts the top of the Expert heading at the top of the window, as the mockup's default shot has it. */
async function scrollToExpert(page: Page): Promise<void> {
  await page.evaluate(() => {
    const head = document.getElementById('md-expert-head');
    const scroller = head?.closest('main') ?? null;
    if (head === null || scroller === null) return;
    scroller.scrollTop += head.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 24;
  });
}

async function scrollToEnd(page: Page): Promise<void> {
  await page.evaluate(() => {
    const scroller = document.getElementById('md-expert-head')?.closest('main');
    if (scroller) scroller.scrollTop = scroller.scrollHeight;
  });
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the Expert view in ${theme} and ${lang}: raw arguments typed, then the whole page; no overflow, no problem`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=resident&lang=${lang}&${FULL}`, theme);
      await typeRaw(page, RAW);
      await scrollToExpert(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath(RUN, SHOT, `ready-${theme}-${lang}`) });

      await scrollToEnd(page);
      await settled(page);
      await page.screenshot({ path: shotPath(RUN, SHOT, `raw-${theme}-${lang}`) });

      await page.setViewportSize({ width: 1440, height: 2400 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath(RUN, SHOT, `full-${theme}-${lang}`) });

      await page.setViewportSize({ width: 800, height: 520 });
      await scrollToExpert(page);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await expect(applyButton(page)).toBeInViewport();
      await page.screenshot({ path: shotPath(RUN, SHOT, `ready-${theme}-${lang}-small`) });
      await page.setViewportSize({ width: 800, height: 2600 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath(RUN, SHOT, `full-${theme}-${lang}-small`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('the findings, a failed probe and the locks of an engine with fewer settings in dark and light: no overflow, no problem', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  for (const theme of THEMES) {
    await open(page, 'scenario=resident&lang=en&profile=full&probe=failed', theme, 'gale-code-24b');
    await row(page, 'speculative').getByRole('radio', { name: 'MTP' }).click();
    await rested(page);
    await expect(findings(page)).toBeVisible();
    await scrollToExpert(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, SHOT, `findings-${theme}-en`) });
    await open(page, 'scenario=resident&lang=en', theme, 'cinder-27b-awq');
    await scrollToExpert(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, SHOT, `locked-${theme}-en`) });
  }
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

test('a 720 x 450 window at 200 % zoom does not overflow in the Expert view', async ({ browser, baseURL }) => {
  const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2, baseURL });
  const page = await context.newPage();
  await open(page, `scenario=resident&lang=en&${FULL}`);
  await typeRaw(page, RAW);
  await scrollToExpert(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath(RUN, SHOT, 'ready-dark-en-zoom200') });
  await context.close();
});

test('a very long raw-argument line stays in its column at 1280 x 800, never under the rail (WIN-270)', async ({ browser, baseURL }) => {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1, baseURL });
  const page = await context.newPage();
  await open(page, `scenario=resident&lang=de&${FULL}`);
  const path = `C:\\Users\\Someone\\AppData\\Local\\InferenceBrain\\models\\${'a-very-long-directory-name-without-any-break-'.repeat(4)}\\model.gguf`;
  await typeRaw(page, `--ctx-size 131072 --lora ${path} --override-kv ${'x'.repeat(160)}`);
  await page.locator(`#md-raw`).scrollIntoViewIfNeeded();
  await settled(page);
  const column = await page.locator('#md-raw > div').last().boundingBox();
  const rail = await page.locator('[aria-labelledby="md-rail-title"]').boundingBox();
  if (column === null || rail === null) throw new Error('the raw row and the rail are drawn');
  expect(column.x + column.width).toBeLessThanOrEqual(rail.x);
  for (const part of [raw(page), page.getByRole('group', { name: 'Effektiver Aufruf' })]) {
    const box = await part.boundingBox();
    if (box === null) throw new Error('the field and the command are drawn');
    expect(box.x + box.width, await part.evaluate((node) => node.tagName)).toBeLessThanOrEqual(column.x + column.width + 0.5);
  }
  // The copy button keeps its words: the header row is not squeezed by the command under it.
  await expect(page.locator('#md-raw').getByRole('button', { name: 'Aufruf kopieren' })).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await context.close();
});

test.describe('the typed profile', () => {
  test('shows what the launch has, row by row, under the Simple card', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await expect(profile(page).getByRole('radiogroup', { name: 'Memory placement' }).getByRole('radio', { name: 'Auto-fit' })).toBeChecked();
    await expect(profile(page).getByRole('radiogroup', { name: 'KV cache precision' }).getByRole('radio', { name: 'q8_0' })).toBeChecked();
    await expect(profile(page).getByRole('radiogroup', { name: 'Speculative decoding' }).getByRole('radio', { name: 'MTP' })).toBeChecked();
    await expect(row(page, 'speculative').getByRole('spinbutton', { name: 'Draft tokens per step' })).toHaveAttribute('aria-valuenow', '3');
    await expect(row(page, 'slots').getByRole('spinbutton', { name: 'Parallel slots' })).toHaveAttribute('aria-valuenow', '2');
    await expect(row(page, 'reasoning').getByRole('textbox', { name: 'Reasoning budget in tokens' })).toHaveValue('8192');
    await expect(row(page, 'sampling')).toContainText('temp 0.6 · top_p 0.95 · top_k 20 · min_p 0');
    await expect(row(page, 'vision')).toContainText('mmproj-F16.gguf');
    await expect(row(page, 'speculative')).toContainText('MTP head found in the model');
  });

  test('a choice is staged, named in the bar, and moves the Simple preset to Custom; nothing is saved', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await record(page);
    await expect(page.locator('#md-preset')).toContainText('Nearly the same answers');
    await row(page, 'kv').getByRole('radio', { name: 'q4_0' }).click();
    await rested(page);
    await expect(row(page, 'kv').getByRole('radio', { name: 'q4_0' })).toBeChecked();
    await expect(bar(page)).toContainText('1 expert setting');
    await expect(page.locator('#md-preset')).toContainText('Custom, from expert values');
    await expect(applyButton(page)).toBeEnabled();
    expect(await sentActions(page, 'edit_model')).toEqual([]);
    await row(page, 'slots').getByRole('button', { name: 'More slots' }).click();
    await rested(page);
    await expect(bar(page)).toContainText('2 expert settings');
    await bar(page).getByRole('button', { name: 'Discard' }).click();
    await expect(row(page, 'kv').getByRole('radio', { name: 'q8_0' })).toBeChecked();
    await expect(bar(page)).toContainText('Running with these settings');
  });

  test('a Simple preset takes back the Expert edits of the values it states', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await row(page, 'kv').getByRole('radio', { name: 'q4_0' }).click();
    await rested(page);
    await page.locator('#md-preset').getByRole('radio', { name: 'Quality' }).click();
    await rested(page);
    await expect(row(page, 'kv').getByRole('radio', { name: 'f16' })).toBeChecked();
    await expect(bar(page)).toContainText('Preset → Quality');
    await expect(bar(page)).not.toContainText('expert setting');
  });

  test('apply saves the typed edits in the profile, then restarts the model that runs', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await record(page);
    await row(page, 'kv').getByRole('radio', { name: 'q4_0' }).click();
    await row(page, 'slots').getByRole('button', { name: 'More slots' }).click();
    await rested(page);
    await applyButton(page).click();
    await expect(toasts(page).filter({ hasText: 'Settings applied' })).toBeVisible();
    const [edit] = await sentActions(page, 'edit_model');
    expect(edit).toMatchObject({ key: MODEL, fields: { profile: { kv: { k: 'q4_0', v: 'q4_0' }, slots: 3 } } });
    expect(await calls(page)).toContain('dispatch control');
    await expect(row(page, 'kv').getByRole('radio', { name: 'q4_0' })).toBeChecked();
    await expect(bar(page)).toContainText('Running with these settings');
  });

  test('a sampling set is chosen from the daemon’s list; the budget takes a number or "unlimited" and says so otherwise', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await expect(row(page, 'sampling').getByRole('combobox', { name: 'Sampling set' })).toHaveText('Qwen recommendation, thinking');
    await row(page, 'sampling').getByRole('combobox', { name: 'Sampling set' }).click();
    await page.getByRole('option', { name: 'Qwen recommendation, coding' }).click();
    await rested(page);
    await expect(bar(page)).toContainText('1 expert setting');
    await expect(row(page, 'sampling')).toContainText('temp 0.7 · top_p 0.8 · top_k 20 · min_p 0');
    const budget = row(page, 'reasoning').getByRole('textbox', { name: 'Reasoning budget in tokens' });
    await budget.fill('8k');
    await expect(row(page, 'reasoning')).toContainText('A whole number of tokens, or “unlimited”.');
    await budget.fill('unlimited');
    await rested(page);
    await expect(row(page, 'reasoning')).not.toContainText('A whole number of tokens');
    await expect(page.locator('#md-thinking')).toContainText('Thorough');
  });

  test('placement: Layers turns on the count, and the count is staged', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    const count = row(page, 'placement').getByRole('spinbutton', { name: 'GPU layers' });
    await expect(count).toHaveAttribute('aria-disabled', 'true');
    await row(page, 'placement').getByRole('radio', { name: 'Layers' }).click();
    await rested(page);
    await expect(count).not.toHaveAttribute('aria-disabled', 'true');
    await expect(count).toHaveAttribute('aria-valuenow', '48');
    await expect(row(page, 'placement')).toContainText('of 48');
    await row(page, 'placement').getByRole('button', { name: 'Fewer' }).click();
    await rested(page);
    await expect(count).toHaveAttribute('aria-valuenow', '47');
  });
});

test.describe('every_locked_knob_shows_its_reason', () => {
  test('the engine’s reasons stay visible, each with the way to what to do instead', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    const placement = row(page, 'placement');
    await expect(placement).toContainText('`tensor_overrides` cannot be written in the order its options have in `args`');
    await expect(placement.getByRole('button', { name: 'Edit the raw arguments' })).toBeVisible();
    const kv = row(page, 'kv');
    await expect(kv.getByRole('radio', { name: 'turbo3' })).toBeDisabled();
    await expect(kv).toContainText('turbo3 is not available: only in the llama.cpp build “turboquant”. Active is llama-cpp.');
    await expect(row(page, 'speculative').getByRole('radio', { name: 'Draft model' })).toBeDisabled();
    await expect(row(page, 'speculative')).toContainText('Draft model is not available: no small model with the same tokenizer on this PC.');
    expect(await seriousViolations(page)).toEqual([]);
  });

  test('the link to the raw arguments takes focus to the field, the one to the build leads to Engines', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await row(page, 'placement').getByRole('button', { name: 'Edit the raw arguments' }).click();
    await expect(raw(page)).toBeFocused();
    await row(page, 'kv').getByRole('button', { name: 'Switch build' }).click();
    await expect(page.getByRole('heading', { name: 'Engines', level: 1 })).toBeVisible();
  });

  test('an engine without the settings says so row by row; the probe says it is for llama.cpp only', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en', 'dark', 'cinder-27b-awq');
    for (const id of ['placement', 'speculative', 'reasoning', 'vision']) {
      await expect(row(page, id)).toContainText('This engine has no such setting.');
    }
    await expect(row(page, 'kv')).toContainText('does not list the cache types of this engine yet');
    await expect(probe(page)).toContainText('The context probe works with llama.cpp only');
    await expect(probe(page).getByRole('button', { name: 'Start probe' })).toBeDisabled();
    await expect(probe(page).getByRole('button', { name: 'Estimate' })).toBeDisabled();
  });

  test('a daemon that cannot give the facts says what it cannot tell, and offers no option it cannot vouch for', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&profile=full&expert=off');
    await expect(row(page, 'speculative').getByRole('radio', { name: 'Draft model' })).toBeDisabled();
    await expect(row(page, 'speculative')).toContainText('this page cannot tell yet which small models on this PC match');
    await expect(row(page, 'sampling').getByRole('combobox', { name: 'Sampling set' })).toBeDisabled();
    await expect(row(page, 'sampling')).toContainText('No sets of sampling values are known for this model');
    await expect(row(page, 'kv').getByRole('radio', { name: 'turbo3' })).toHaveCount(0);
    await expect(row(page, 'vision')).toContainText('The projector file is not known to this page yet.');
  });
});

test.describe('the raw arguments', () => {
  test('precedence_ladder_order: raw arguments, expert, preset, engine default', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    const ladder = expertRegion(page).getByRole('list', { name: 'Precedence, strongest first' });
    await expect(ladder.getByRole('listitem')).toHaveText(['Raw arguments', 'Expert', 'Preset', 'Engine default']);
  });

  test('raw_argument_locks_the_typed_control_and_shows_the_badge: the memory slider, with the argument named', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await expect(page.getByRole('slider')).toBeEnabled();
    await typeRaw(page, RAW);
    await expect(page.getByRole('slider')).toBeDisabled();
    await expect(page.locator('#md-context')).toContainText('Set by raw argument');
    await expect(page.locator('#md-context')).toContainText('--ctx-size');
    await expect(bar(page)).toContainText('Raw arguments changed');
    await expect(applyButton(page)).toBeEnabled();
    await expect(raw(page)).toHaveValue(RAW);
  });

  test('applying a slot count replaces its raw argument and keeps the other arguments', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await record(page);
    await typeRaw(page, '--parallel 3 --jinja');
    const slots = row(page, 'slots');
    await expect(slots).toContainText('Applying a new slot count replaces the raw argument --parallel.');
    await expect(slots.getByRole('spinbutton', { name: 'Parallel slots' })).toHaveAttribute('aria-valuenow', '3');
    await slots.getByRole('button', { name: 'More slots' }).click();
    await rested(page);
    await applyButton(page).click();

    const dialog = page.getByRole('dialog', { name: 'The arguments of this model change once' });
    await expect(dialog).toBeVisible();
    await dialog.getByRole('button', { name: 'Apply and restart' }).click();
    await expect.poll(() => sentActions(page, 'edit_model')).toHaveLength(1);
    const [edit] = await sentActions(page, 'edit_model');
    expect(edit).toMatchObject({ key: MODEL, fields: { args: ['--jinja'], profile: { slots: 4 } } });
  });

  test('conflicts and command_preview_strikes_overridden_flags: the replaced flag is struck, the raw ones are marked', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await typeRaw(page, RAW);
    const row_ = page.locator('#md-raw');
    await expect(row_.getByRole('list', { name: 'Conflicts' }).getByRole('listitem')).toHaveText([/--ctx-size\s+overrides memory above/]);
    const command = row_.getByRole('group', { name: 'Effective command' });
    await expect(command.locator('s')).toHaveText([/-c 524288/]);
    await expect(command.locator('mark')).toHaveText([/--ctx-size 131072/, /--no-mmap/]);
    await expect(command).toContainText('server');
    await expect(row_).toContainText('Marked: from raw arguments. Struck: replaced by a raw argument.');
    expect(await seriousViolations(page)).toEqual([]);
  });

  test('the command folds, is open at first, and copies what runs without the struck part', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await typeRaw(page, RAW);
    const row_ = page.locator('#md-raw');
    const toggle = row_.getByRole('button', { name: 'Effective command' });
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    await row_.getByRole('button', { name: 'Copy command' }).click();
    await expect(row_.getByRole('button', { name: 'Copied' })).toBeVisible();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(copied).toContain('--ctx-size 131072');
    expect(copied).not.toContain('-c 524288');
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await expect(row_.getByRole('group', { name: 'Effective command' })).toBeHidden();
    await toggle.click();
    await expect(row_.getByRole('group', { name: 'Effective command' })).toBeVisible();
  });

  test('apply saves the arguments as typed, and the field then shows them as saved', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await record(page);
    await typeRaw(page, '--no-mmap -m "a b.gguf"');
    await applyButton(page).click();
    await expect(toasts(page).filter({ hasText: 'Settings applied' })).toBeVisible();
    const [edit] = await sentActions(page, 'edit_model');
    expect(edit).toMatchObject({ key: MODEL, fields: { args: ['--no-mmap', '-m', 'a b.gguf'] } });
    await expect(raw(page)).toHaveValue('--no-mmap -m "a b.gguf"');
    await expect(bar(page)).toContainText('Running with these settings');
  });

  test('a typed edit of a setting that a raw argument states opens the diff first, and the typed arguments go with it', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&profile=full', 'dark', 'gale-code-24b');
    await record(page);
    await row(page, 'kv').getByRole('radio', { name: 'q4_0' }).click();
    await rested(page);
    await typeRaw(page, '--jinja -ctk q8_0 -ctv q8_0 --no-mmap');
    await applyButton(page).click();
    const dialog = page.getByRole('dialog', { name: 'The arguments of this model change once' });
    await expect(dialog).toBeVisible();
    expect(await sentActions(page, 'edit_model')).toEqual([]);
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(toasts(page).filter({ hasText: 'Settings saved' })).toBeVisible();
    const [edit] = await sentActions(page, 'edit_model');
    expect(edit).toMatchObject({ key: 'gale-code-24b', fields: { args: ['--jinja', '--no-mmap'] } });
  });

  test('a daemon that cannot preview unsaved arguments says the command shows what is saved', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}&expert=off`);
    await typeRaw(page, RAW);
    await expect(page.locator('#md-raw')).toContainText('cannot preview arguments before they are saved');
    await expect(page.locator('#md-raw').getByRole('group', { name: 'Effective command' }).locator('mark')).toHaveText([/--jinja/]);
    await expect(applyButton(page)).toBeEnabled();
  });

  test('a refused save keeps the arguments typed and shows the daemon’s words', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await typeRaw(page, '--no-mmap');
    await refuseNext(page, 'The catalog is read-only.', 'job');
    await applyButton(page).click();
    await expect(page.getByRole('alert').filter({ hasText: 'The settings were not saved: The catalog is read-only.' })).toBeVisible();
    await expect(raw(page)).toHaveValue('--no-mmap');
  });
});

test.describe('the findings of the model file', () => {
  test('warnings_render_with_their_codes_and_words', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&profile=full', 'dark', 'gale-code-24b');
    await expect(findings(page)).toBeVisible();
    await expect(findings(page)).toContainText('The cache type does not divide the head size');
    await expect(findings(page)).toContainText('Rule R-02');
    await expect(findings(page)).toContainText("head size 80 is not a multiple of q8_0's block of 32");
    await expect(findings(page)).toContainText('Why: the block of a quantised K/V cache type must divide the attention head size');
    await row(page, 'speculative').getByRole('radio', { name: 'MTP' }).click();
    await rested(page);
    await expect(findings(page)).toContainText('Rule R-10');
    await expect(findings(page)).toContainText('The model file may have no MTP head');
    await expect(findings(page).getByRole('listitem')).toHaveCount(2);
    expect(await seriousViolations(page)).toEqual([]);
  });

  test('says nothing when the file has nothing to say', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await expect(findings(page)).toHaveCount(0);
  });

  test('the DE page words the title and the code in German, and keeps the library’s own sentence', async ({ page }) => {
    await open(page, 'scenario=resident&lang=de&profile=full', 'dark', 'gale-code-24b');
    await expect(findings(page)).toContainText('Der Cache-Typ teilt die Kopfgröße nicht');
    await expect(findings(page)).toContainText('Regel R-02');
  });
});

test.describe('the context probe', () => {
  const asked = (page: Page): Promise<number> => calls(page).then((all) => all.filter((call) => call === 'dispatch control').length);

  test('probe_state_machine: idle, estimating by the daemon, running, done with a recommendation', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&profile=full');
    await expect(probe(page)).toContainText('No probe of this model yet');
    await probe(page).getByRole('button', { name: 'Estimate' }).click();
    await expect(probe(page)).toContainText('Estimate: about 212K tokens');
    await expect(probe(page)).toContainText('worked out from the size of the file');
    await probe(page).getByRole('button', { name: 'Start probe' }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Start probe' }).click();
    await expect(probe(page).getByRole('status')).toContainText('Probing');
    await expect(probe(page).getByRole('button', { name: 'Cancel probe' })).toBeVisible();
    await expect(probe(page).getByRole('button', { name: 'Start probe' })).toHaveCount(0);
    await expect(probe(page)).toContainText('Recommendation: 212K tokens', { timeout: 15_000 });
    await expect(probe(page)).toContainText('Quick · 4 of 5 cases worked');
    await expect(probe(page)).toContainText('229,376 tokens · 61.4 tokens per second');
    await expect(probe(page).getByRole('button', { name: 'Adopt recommendation' })).toBeVisible();
    await expect(probe(page).getByRole('button', { name: 'Start probe' })).toBeEnabled();
  });

  test('start_probe_requires_the_explicit_confirmation: the dialog says it occupies the model, and nothing is sent before the yes', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&profile=full');
    await record(page);
    const before = await asked(page);
    await probe(page).getByRole('button', { name: 'Start probe' }).click();
    const dialog = page.getByRole('dialog', { name: 'Start the probe?' });
    await expect(dialog).toContainText('The model is occupied until it ends: requests to it wait.');
    expect(await asked(page)).toBe(before);
    // the dialog is still fading in: axe reads the contrast of what has settled
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: shotPath(RUN, SHOT, 'probe-dialog-dark-en') });
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog).toBeHidden();
    expect(await asked(page)).toBe(before);
    await probe(page).getByRole('button', { name: 'Start probe' }).click();
    await page.getByRole('radio', { name: /Thorough/ }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Start probe' }).click();
    await expect(probe(page).getByRole('status')).toBeVisible();
    const [start] = await sentActions(page, 'control');
    expect(start).toMatchObject({ command: { action: 'context_probe', op: 'start', model: MODEL, preset: PRESET, depth: 'deep' } });
  });

  test('a probe that runs can be cancelled, and the card says it was', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&profile=full&probe=running');
    await expect(probe(page).getByRole('status')).toContainText('Probing: 1 case done, 1 worked');
    await expect(probe(page).getByRole('status')).toContainText('Now trying 131,072 tokens');
    await expect(probe(page).getByRole('progressbar')).toBeVisible();
    await probe(page).getByRole('button', { name: 'Cancel probe' }).click();
    await expect(probe(page)).toContainText('The last probe of this model was cancelled.', { timeout: 10_000 });
    await expect(probe(page).getByRole('button', { name: 'Start probe' })).toBeEnabled();
    await expect(probe(page).getByRole('button', { name: 'Adopt recommendation' })).toHaveCount(0);
  });

  test('a failed probe says why', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&profile=full&probe=failed');
    await expect(probe(page)).toContainText('The last probe of this model failed: the model did not load again after the run');
    await expect(probe(page).getByRole('button', { name: 'Adopt recommendation' })).toHaveCount(0);
  });

  test('adopt_recommendation_stages_but_does_not_save: the slider moves, the bar names it, nothing is sent', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await record(page);
    await expect(page.getByRole('slider')).toHaveAttribute('aria-valuetext', '256K tokens');
    await probe(page).getByRole('button', { name: 'Adopt recommendation' }).click();
    await rested(page);
    await expect(page.getByRole('slider')).toHaveAttribute('aria-valuetext', '212K tokens');
    await expect(probe(page).getByRole('status')).toContainText('The memory slider is at 212K. Apply to use it.');
    await expect(bar(page)).toContainText('Memory 256K → 212K');
    await expect(applyButton(page)).toBeEnabled();
    expect(await sentActions(page, 'edit_model')).toEqual([]);
    expect(await sentActions(page, 'control')).toEqual([]);
    await applyButton(page).click();
    await expect(toasts(page).filter({ hasText: 'Settings applied' })).toBeVisible();
    const [edit] = await sentActions(page, 'edit_model');
    // The row states its memory as `context`, the total over its slots: that is where the edit goes.
    expect(edit).toMatchObject({ key: MODEL, fields: { context: 217_088 } });
  });

  test('a refusal shows the daemon’s words and the card stays usable', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&profile=full');
    await refuseNext(page, 'The GPU is lent to another app.', 'job');
    await probe(page).getByRole('button', { name: 'Estimate' }).click();
    await expect(probe(page).getByRole('alert')).toContainText('Not done: The GPU is lent to another app.');
    await expect(probe(page).getByRole('button', { name: 'Estimate' })).toBeEnabled();
  });

  test('the estimate of a model that does not run is refused in the daemon’s words', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en', 'dark', 'dune-scout-17b');
    await probe(page).getByRole('button', { name: 'Estimate' }).click();
    await expect(probe(page).getByRole('alert')).toContainText('Load this model first.');
  });

  test('the DE card words everything in German', async ({ page }) => {
    await open(page, 'scenario=resident&lang=de&profile=full&probe=done');
    await expect(probe(page)).toContainText('Empfehlung: 212K Tokens');
    await expect(probe(page).getByRole('button', { name: 'Empfehlung übernehmen' })).toBeVisible();
    await expect(probe(page).getByRole('button', { name: 'Probe starten' })).toBeVisible();
    await probe(page).getByRole('button', { name: 'Probe starten' }).click();
    await expect(page.getByRole('dialog', { name: 'Probe starten?' })).toBeVisible();
  });
});

test.describe('the page around', () => {
  test('provenance_slot: a place for the recipe, empty and without room for a model no recipe is about', async ({ page }) => {
    // The recipes of the fixture are about other models: this one has none, so the place is there and empty.
    await open(page, 'scenario=resident&lang=en', 'dark', 'ember-flash');
    const slot = page.locator('#md-provenance');
    await expect(slot).toBeAttached();
    await expect(slot).toBeHidden();
    await expect(slot).toBeEmpty();
  });

  test('the Expert controls come into view ahead of the Simple controls', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await page.getByRole('tab', { name: 'Simple' }).click();
    await page.getByRole('tab', { name: 'Expert' }).click();
    await expect(page.locator('#md-expert-head')).toBeInViewport();
    const ids = ['md-context', 'md-preset', 'md-vision', 'md-thinking'];
    const tops = async (): Promise<number[]> => (await Promise.all(ids.map((id) => page.locator(`#${id}`).boundingBox()))).map((box) => box?.y ?? Number.NaN);
    const before = await tops();
    expect([...before].sort((a, b) => a - b)).toEqual(before);
    await row(page, 'kv').getByRole('radio', { name: 'q4_0' }).click();
    await typeRaw(page, RAW);
    // The Simple controls keep their order while Expert edits are staged.
    const after = await tops();
    expect([...after].sort((a, b) => a - b)).toEqual(after);
    const first = await page.locator('#md-context').boundingBox();
    const expert = await page.locator('#md-expert-head').boundingBox();
    expect((expert?.y ?? 0) < (first?.y ?? 0)).toBe(true);
  });

  test('the Expert section is the Simple page’s own: switching back to Simple hides it, keeping what is staged', async ({ page }) => {
    await open(page, `scenario=resident&lang=en&${FULL}`);
    await row(page, 'kv').getByRole('radio', { name: 'q4_0' }).click();
    await rested(page);
    await page.getByRole('tab', { name: 'Simple' }).click();
    await expect(expertRegion(page)).toBeHidden();
    await expect(bar(page)).toContainText('1 expert setting');
    await page.getByRole('tab', { name: 'Expert' }).click();
    await expect(row(page, 'kv').getByRole('radio', { name: 'q4_0' })).toBeChecked();
  });
});
