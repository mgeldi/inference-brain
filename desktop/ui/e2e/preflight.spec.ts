import type { IbEvent, Dashboard } from '../src/api/types.ts';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The memory preflight modal against the fixture build. The fixture daemon judges a start by its
// estimate against what the card has for it (`?preflight=block`, `?preflight=warn`, see
// `fixturePreflight.ts`): in `ready`, a restart of Aster needs 27.4 GB of a card that has 26 GB for
// it, and 128K of memory instead of 256K is the largest that fits. The pictures go to
// target/desktop-shots/preflight/ (`home-preflight-<theme>-<lang>.png`, `-small-`, `-zoom200-`) for
// the visual protocol (`pnpm compare home preflight dark`).

type Theme = (typeof THEMES)[number];
type Lang = (typeof LANGS)[number];

const START = /^(Start model|Modell starten)$/;
const RUN = 'preflight';

/** Opens `route` of the fixture build with the memory check of the fixture daemon on. */
async function open(page: Page, query: string, theme: Theme = 'dark', route = ''): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/${route}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const dialog = (page: Page): Locator => page.getByRole('dialog');
const options = (page: Page): Locator => dialog(page).getByRole('radiogroup').getByRole('radio');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');

/** Asks Home to restart the running model: the start the check refuses in the `ready` scenario. */
async function restart(page: Page): Promise<void> {
  // The menu button and the second entry (stop, restart, logs), whatever language the labels are in.
  await page.locator('main button[aria-haspopup="menu"]').first().click();
  await page.getByRole('menuitem').nth(1).click();
}

/** Waits until the modal has worked out its ways (it shows placeholders until then). */
async function decided(page: Page): Promise<void> {
  await expect(dialog(page)).toBeVisible();
  await expect(dialog(page).getByRole('radiogroup')).toBeVisible();
  await settled(page);
}

/** The modal over Home, the way the mockup shows it. */
async function openModal(page: Page, lang: Lang = 'en', theme: Theme = 'dark', hook = false): Promise<void> {
  await open(page, `scenario=resident&preflight=block&lang=${lang}`, theme);
  if (hook) await setUpHook(page);
  await restart(page);
  await decided(page);
}

/** Puts a hook that applies to every model into the settings the window reads, as the shell's product event would. */
function setUpHook(page: Page): Promise<void> {
  return page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as {
      productSnapshot(): Promise<{ catalog: { settings: Record<string, unknown> } }>;
      push(event: unknown): void;
    };
    const snapshot = await api.productSnapshot();
    const hook = { name: 'voice-assistant', url: 'http://127.0.0.1:8765/api/gpu/release', timeout_ms: 5000, skip_models: [] };
    api.push({
      kind: 'product',
      snapshot: { ...snapshot, catalog: { ...snapshot.catalog, settings: { ...snapshot.catalog.settings, pre_start_hooks: [hook] } } },
    });
  });
}

test.describe('the modal', () => {
  test('a_409_opens_the_modal_with_the_rail_from_the_numbers', async ({ page }) => {
    await openModal(page);
    const modal = dialog(page);

    await expect(modal).toHaveAccessibleName('Aster 35B-A3B does not quite fit right now');
    await expect(modal).toContainText('The memory check before the start measured: Aster 35B-A3B needs about 27.4 GB of GPU memory. 26 GB are free for it.');
    await expect(modal).toContainText('Nothing was stopped: the model that runs now keeps running.');
    // The rail: other programs 6 GB, the model's weights 21.4 GB, the rest of the estimate 6 GB, and 1.4 GB with no room.
    await expect(modal.getByRole('img', { name: 'Other apps 6 GB, Aster 35B-A3B 27.4 GB, of which 1.4 GB are over the limit' })).toBeVisible();
    await expect(modal.getByText('GPU · 32 GB')).toBeVisible();
    await expect(modal.getByText('1.4 GB', { exact: true }).first()).toBeVisible();
    await expect(modal.getByText('too little')).toBeVisible();
    for (const [label, value] of [['Other apps', '6.0'], ['Aster 35B-A3B', '21.4'], ['Memory and engine', '6.0'], ['Missing', '1.4']] as const) {
      await expect(modal.getByRole('listitem').filter({ hasText: label })).toContainText(value);
    }
    await expect(modal.getByText(/^Measured \d\d:\d\d$/)).toBeVisible();
    // The refused restart changed nothing: the model still runs and was not asked to stop.
    expect(await calls(page)).toEqual(expect.arrayContaining(['dispatch control']));
    expect(await page.locator('h1').textContent()).toContain('Aster');
    expect(await seriousViolations(page)).toEqual([]);
    // The same modal when no hook is set up: the third way keeps its place and says why.
    await page.screenshot({ path: shotPath(RUN, 'home', 'preflight-nohook-dark-en') });
  });

  test('the_recommended_option_is_less_memory_and_computes_a_fitting_context', async ({ page }) => {
    await openModal(page);

    const less = options(page).first();
    await expect(less).toBeChecked();
    await expect(less).toContainText('Start with 128K instead of 256K memory');
    await expect(less).toContainText('Fits · 0.6 GB free');
    await expect(dialog(page).getByRole('button', { name: 'Start with 128K' })).toBeVisible();
    await expect(options(page)).toHaveCount(3);

    // It saves the memory through the edit action, then starts again: the same start the page asked for.
    await dialog(page).getByRole('button', { name: 'Start with 128K' }).click();
    await expect(dialog(page)).toBeHidden();
    const made = await calls(page);
    expect(made.filter((call) => call === 'dispatch edit_model')).toHaveLength(1);
    expect(made.filter((call) => call === 'dispatch control')).toHaveLength(2);
    expect(made.indexOf('dispatch edit_model')).toBeGreaterThan(made.indexOf('dispatch control'));
    await expect(page.locator('h1')).toContainText('Aster');
    expect(await page.evaluate(() => (Reflect.get(window, 'ibFixture') as { calls: string[] }).calls.length)).toBeGreaterThan(2);
  });

  test('the_hook_option_is_disabled_with_reason_when_no_hook_is_configured', async ({ page }) => {
    await openModal(page);
    const hook = options(page).nth(2);

    await expect(hook).toBeDisabled();
    await expect(hook).toContainText('Ask the app holding the GPU to free memory first');
    await expect(dialog(page)).toContainText('No hook is set up. Add one in Settings, under Hooks before start.');

    // With a hook set up the way opens, names the hook and says how long it waits; a tick of it asks again and measures again.
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await setUpHook(page);
    await restart(page);
    await decided(page);
    const open = options(page).nth(2);
    await expect(open).toBeEnabled();
    await expect(open).toContainText('Ask voice-assistant to free memory first');
    await expect(open).toContainText('Waits up to 5 s');
    await open.click();
    await dialog(page).getByRole('button', { name: 'Ask and start' }).click();
    // The fixture's card is still too small, so the modal measures once more and stays.
    await expect(dialog(page)).toBeVisible();
    await decided(page);
    expect((await calls(page)).filter((call) => call === 'dispatch control')).toHaveLength(3);
  });

  test('the_system_memory_way_is_offered_with_its_cost_and_saves_the_placement', async ({ page }) => {
    await openModal(page);
    const system = options(page).nth(1);

    await expect(system).toBeEnabled();
    await expect(system).toContainText('Move part of the model to system memory');
    await expect(system).toContainText('Slower');
    await system.click();
    await dialog(page).getByRole('button', { name: 'Move part and start' }).click();
    await expect(dialog(page)).toBeHidden();
    expect((await calls(page)).filter((call) => call === 'dispatch edit_model')).toHaveLength(1);
  });

  test('start_anyway_sends_override_true_after_a_second_confirmation', async ({ page }) => {
    await openModal(page);
    const before = (await calls(page)).filter((call) => call === 'dispatch control').length;

    await dialog(page).getByRole('button', { name: 'Start anyway' }).click();
    // The first press only asks again: nothing was sent, and focus is on the safe button.
    await expect(dialog(page)).toHaveAccessibleName('Start Aster 35B-A3B anyway?');
    await expect(dialog(page)).toContainText('may stop with “out of memory”');
    await expect(dialog(page).getByRole('button', { name: 'Back' })).toBeFocused();
    expect((await calls(page)).filter((call) => call === 'dispatch control')).toHaveLength(before);

    await dialog(page).getByRole('button', { name: 'Back' }).click();
    await expect(dialog(page)).toHaveAccessibleName('Aster 35B-A3B does not quite fit right now');
    await dialog(page).getByRole('button', { name: 'Start anyway' }).click();
    await dialog(page).getByRole('button', { name: 'Yes, start anyway' }).click();

    await expect(dialog(page)).toBeHidden();
    expect((await calls(page)).filter((call) => call === 'dispatch control')).toHaveLength(before + 1);
    // The start that went ahead says what the check measured, in the window's words.
    await expect(toasts(page).filter({ hasText: 'The memory check before the start measured' })).toBeVisible();
    expect(await calls(page)).not.toContain('dispatch edit_model');
  });

  test('focus_is_trapped_and_returned', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&preflight=block&lang=en');
    const opener = page.getByRole('button', { name: START });
    await opener.focus();
    await page.keyboard.press('Enter');
    await decided(page);

    // Focus starts inside, and no number of Tab or Shift+Tab leaves.
    expect(await page.evaluate(() => document.activeElement?.closest('[role="dialog"]') !== null)).toBe(true);
    for (let step = 0; step < 12; step += 1) {
      await page.keyboard.press('Tab');
      expect(await page.evaluate(() => document.activeElement?.closest('[role="dialog"]') !== null)).toBe(true);
    }
    await page.keyboard.press('Shift+Tab');
    expect(await page.evaluate(() => document.activeElement?.closest('[role="dialog"]') !== null)).toBe(true);

    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(opener).toBeFocused();
    // Cancelled: nothing was saved and nothing was started.
    expect(await calls(page)).not.toContain('dispatch edit_model');
  });

  test('a warning raised in German reads in English once the window is switched', async ({ page }) => {
    // A German memory toast stood in the English window.
    await open(page, 'scenario=stopped-by-user&preflight=warn&lang=de');
    await page.getByRole('button', { name: START }).click();
    await expect(toasts(page).filter({ hasText: /^Die Speicherprüfung vor dem Start hat gemessen: / })).toBeVisible();
    await page.getByRole('button', { name: 'Inference Brain', exact: true }).click();
    await page.getByRole('menuitem', { name: /^Sprache/ }).click();
    await page.getByRole('menuitemradio', { name: 'English' }).click();
    await expect(toasts(page).filter({ hasText: /^The memory check before the start measured: / })).toBeVisible();
    await expect(toasts(page).filter({ hasText: 'Speicherprüfung' })).toHaveCount(0);
  });

  test('a_warning_success_only_toasts_in_the_window_language', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&preflight=warn&lang=de');
    await page.getByRole('button', { name: START }).click();
    const toast = toasts(page).filter({ hasText: /^Die Speicherprüfung vor dem Start hat gemessen: / });
    await expect(toast).toBeVisible();
    await expect(toast).not.toContainText('may not fit');
  });

  test('a_warning_success_only_toasts', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&preflight=warn&lang=en');

    await page.getByRole('button', { name: START }).click();

    // The warning is worded from the figures the reply carries, in the window's language and with the
    // model's name, not as the daemon's English sentence.
    const toast = toasts(page).filter({ hasText: /^The memory check before the start measured: .+ needs about .+ of GPU memory\. .+ are free for it\./ });
    await expect(toast).toBeVisible();
    await expect(toast).not.toContainText('MiB');
    await expect(toast).not.toContainText('aster-35b-a3b');
    await expect(dialog(page)).toHaveCount(0);
    expect(await calls(page)).not.toContain('dispatch edit_model');
  });

  test('a refusal without the figures is words under the head, not a modal', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&lang=en');
    await refuseNext(page, 'The daemon answered 503: the GPU is lent.', 'job');

    await page.getByRole('button', { name: START }).click();

    await expect(page.getByRole('alert').filter({ hasText: 'The daemon answered 503: the GPU is lent.' })).toBeVisible();
    await expect(dialog(page)).toHaveCount(0);
  });
});

test.describe('every way to start a model asks the same modal', () => {
  test('Home: starting a stopped model', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&preflight=block&lang=en');
    await page.getByRole('button', { name: START }).click();
    await decided(page);

    await expect(dialog(page)).toHaveAccessibleName('Aster 35B-A3B does not quite fit right now');
    await expect(options(page).first()).toContainText('Start with 128K instead of 256K memory');
    await dialog(page).getByRole('button', { name: 'Start with 128K' }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(page.locator('h1')).toContainText('Aster');
  });

  test('Models: loading a model from a card, and from the list', async ({ page }) => {
    await open(page, 'scenario=stopped-by-user&preflight=block&lang=en', 'dark', 'models');
    const opener = page.getByRole('button', { name: /^Load/ }).first();
    await opener.click();
    await decided(page);
    await expect(dialog(page)).toContainText('Aster 35B-A3B');

    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(opener).toBeFocused();

    await open(page, 'scenario=stopped-by-user&preflight=block&lang=en&view=list', 'dark', 'models');
    await page.getByRole('button', { name: /^Load/ }).first().click();
    await decided(page);
    await expect(dialog(page)).toContainText('Aster 35B-A3B');
  });

  test('Model detail: an external switch while the preflight dialog is open keeps the edit for next start', async ({ page }) => {
    await open(page, 'scenario=resident&preflight=block&lang=en', 'dark', 'models/aster-35b-a3b');
    await page.getByRole('slider').focus();
    await page.keyboard.press('ArrowLeft');
    await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
    await page.locator('#md-bar').getByRole('button').last().click();
    await decided(page);
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { dashboard(): Promise<Dashboard>; push(event: IbEvent): void };
      const dashboard = await api.dashboard();
      api.push({ kind: 'dashboard', dashboard: { ...dashboard, status: { ...dashboard.status, model: 'borealis-27b', transition: null } } });
    });
    await dialog(page).getByRole('button', { name: 'Start with 128K' }).click();
    await expect(dialog(page)).toBeHidden();
    await expect(toasts(page).filter({ hasText: 'Settings saved' })).toBeVisible();
    await expect(page.locator('#md-bar')).not.toContainText('restart did not happen');
    expect(await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { dashboard(): Promise<Dashboard> };
      return (await api.dashboard()).status.model;
    })).toBe('borealis-27b');
  });

  test('Model detail: a restart that applying causes, Simple and Expert', async ({ page }) => {
    for (const mode of ['simple', 'expert']) {
      await open(page, `scenario=resident&preflight=block&lang=en&mode=${mode}`, 'dark', 'models/aster-35b-a3b');
      await page.getByRole('slider').focus();
      await page.keyboard.press('ArrowLeft');
      await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
      await page.locator('#md-bar').getByRole('button').last().click();
      await decided(page);

      // The memory the page staged (200K) is what the modal offers to lower.
      await expect(options(page).first()).toContainText('Start with 128K instead of 200K memory');
      expect((await calls(page)).filter((call) => call === 'dispatch edit_model')).toHaveLength(1);
      // The page says the settings are saved while the modal decides.
      await expect(page.locator('#md-bar')).toContainText(/Saved, but the restart did not happen/);

      await dialog(page).getByRole('button', { name: 'Start with 128K' }).click();
      await expect(dialog(page)).toBeHidden();
      // The second edit and the second restart came from the modal; the page then says it applied.
      await expect(toasts(page).filter({ hasText: /Applied|applied/ })).toBeVisible();
      await expect(page.locator('#md-bar')).not.toContainText(/restart did not happen/);
    }
  });

  test('Home: a restart of the running model', async ({ page }) => {
    await openModal(page);
    await dialog(page).getByRole('button', { name: 'Start with 128K' }).click();
    await expect(dialog(page)).toBeHidden();
    // Restarted with the memory of the edit: the page after it is Home with a model loading or loaded.
    await expect(page.locator('h1')).toContainText('Aster');
  });
});

test.describe('the modal in every theme and language', () => {
  for (const theme of THEMES) {
    for (const lang of LANGS) {
      test(`clean in ${theme} and ${lang}: no overflow, no problem, nothing foreign, axe clean`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        // The mockup has a hook set up (the third way is open); the shots are of that state.
        await openModal(page, lang, theme, true);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        await page.screenshot({ path: shotPath(RUN, 'home', `preflight-${theme}-${lang}`) });

        // The second step of "start anyway", in the same window.
        // The buttons are Cancel, Start anyway and the primary one, in the language of the page.
        await dialog(page).getByRole('button').nth(-2).click();
        await settled(page);
        expect(await seriousViolations(page)).toEqual([]);
        await page.screenshot({ path: shotPath(RUN, 'home', `preflight-confirm-${theme}-${lang}`) });
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }

  test('German at 800 x 520: nothing is clipped, and the buttons can be reached', async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 520 });
    await openModal(page, 'de', 'dark', true);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, 'home', 'preflight-small-dark-de') });

    // The footer stays in view whatever the height of the window, with the primary action in it.
    const primary = dialog(page).getByRole('button', { name: /^Mit \d+K starten$/ });
    await expect(primary).toBeInViewport({ ratio: 1 });
    await expect(dialog(page).getByRole('button', { name: 'Abbrechen' })).toBeInViewport({ ratio: 1 });
    const box = await dialog(page).boundingBox();
    expect(box?.y ?? -1).toBeGreaterThanOrEqual(0);
    expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(520);
    // The title and the rail are reachable by scrolling the dialog, never clipped by the page.
    await expect(dialog(page).getByRole('heading')).toBeInViewport();
  });

  test('English at 800 x 520 and the pseudo-locale keep every button on the screen', async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 520 });
    for (const lang of ['en', 'xx'] as const) {
      await openModal(page, lang, 'dark', true);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await settled(page);
      await page.screenshot({ path: shotPath(RUN, 'home', `preflight-small-dark-${lang}`) });
      const footer = dialog(page).getByRole('button').last();
      await expect(footer).toBeInViewport({ ratio: 1 });
    }
  });

  test('at 200 % zoom (a 720 x 450 window at 2x)', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2 });
    const page = await context.newPage();
    await openModal(page, 'en', 'dark', true);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, 'home', 'preflight-zoom200-dark-en') });
    await expect(dialog(page).getByRole('button').last()).toBeInViewport({ ratio: 1 });
    await context.close();
  });

  test('reduced motion: the dialog does not travel, and it still opens and closes', async ({ page }) => {
    await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' });
    await page.goto('/?scenario=resident&preflight=block&lang=en&theme=dark#/');
    await ready(page);
    await restart(page);
    await decided(page);

    const duration = await dialog(page).evaluate((element) => Number.parseFloat(getComputedStyle(element).animationDuration));
    expect(duration).toBeLessThan(0.001);
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
  });

  test('when no smaller memory fits, the first way that can be taken is the one chosen', async ({ page }) => {
    // A card of 8 GB: not even the smallest memory fits what is free, and the system memory can take the rest.
    await open(page, 'scenario=resident&preflight=block&lang=en&gpu=8');
    await restart(page);
    await decided(page);

    await expect(options(page).first()).toBeDisabled();
    await expect(dialog(page)).toContainText('Not even the smallest memory fits what is free now.');
    await expect(options(page).nth(1)).toBeChecked();
    await expect(dialog(page).getByRole('button', { name: 'Move part and start' })).toBeEnabled();
    await expect(dialog(page).getByRole('button', { name: 'Cancel' })).toBeEnabled();
    await expect(dialog(page).getByRole('button', { name: 'Start anyway' })).toBeEnabled();
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, 'home', 'preflight-nofit-dark-en') });
    expect(await seriousViolations(page)).toEqual([]);
  });

  test('when nothing can be taken, only leaving and starting anyway are left', async ({ page }) => {
    // The engine cannot place anything in system memory and no memory fits: the primary button has nothing to do.
    await open(page, 'scenario=resident&preflight=block&lang=en&gpu=8');
    await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as { preview: (key: string, edits: { field: string }[]) => Promise<unknown> };
      const original = api.preview.bind(api);
      api.preview = async (key, edits) => {
        const view = (await original(key, edits)) as { knobs: { name: string; gate: unknown }[] };
        const gate = { state: 'locked', reason: 'The engine decides.', link: '' };
        return { ...view, knobs: view.knobs.map((knob) => (knob.name === 'placement.mode' ? { ...knob, gate } : knob)) };
      };
    });
    await restart(page);
    await decided(page);

    await expect(options(page).first()).toBeDisabled();
    await expect(options(page).nth(1)).toBeDisabled();
    await expect(dialog(page)).toContainText('The engine decides.');
    await expect(dialog(page).getByRole('button', { name: 'Start', exact: true })).toBeDisabled();
    await expect(dialog(page).getByRole('button', { name: 'Cancel' })).toBeEnabled();
    await expect(dialog(page).getByRole('button', { name: 'Start anyway' })).toBeEnabled();
  });
});
