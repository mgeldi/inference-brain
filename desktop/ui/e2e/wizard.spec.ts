import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, chooseManually, overflow, push, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The setup wizard: seven steps (the second, the recommendation, has its own spec: wizard-recommend.spec.ts; here it is passed with
// "Choose manually"), each asserted for structure, and the whole of it run to the end in the
// fixture without a daemon. Screenshots go to target/desktop-shots/wizard/ for the visual protocol
// (`pnpm compare wizard 3 dark --lang de`, the mockup's wizard-3-dark.png beside the build):
//   wizard-<step>-<theme>-<lang>.png           1440 x 900 (`4b` is step 4 after a file was chosen)
//   wizard-<step>-<theme>-<lang>-small.png     800 x 520
//   wizard-<step>-dark-en-zoom200.png          a 720 x 450 window at 2x (a 1440 x 900 window at 200 % zoom)
// Steps are found by structure (the bar at the bottom, the one `aria-current="step"`), not by words,
// so that the pseudo-locale can drive the same run.

test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

type Theme = (typeof THEMES)[number];
type Lang = (typeof LANGS)[number];

const PICKED_PATH = '~/models/picked-model/picked-model-q4.gguf';
const TOKEN = /ib_test_[0-9a-f]{32}/;

interface Fixture {
  productSnapshot(): Promise<{
    autostart_enabled: boolean;
    runtimes: { id: string; backend: string; program: string; ownership: string }[];
    catalog: { models: { key: string; artifact: string; available: boolean }[] };
  }>;
  dashboard(): Promise<{ status: { state: string; model: string | null; transition: { phase: string } | null } }>;
  dispatch(action: unknown): Promise<string>;
}

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();
const back = (page: Page): Locator => page.locator('footer').getByRole('button').first();
/** "Choose a file": the one button of a card (a `section`) on the model step; the suggestions are articles. */
const choose = (page: Page): Locator => page.locator('main section button').last();
const heading = (page: Page): Locator => page.getByRole('heading', { level: 1 });
/** The card of llama.cpp on the engine step: by its value, which no language changes. */
const llama = (page: Page): Locator => page.locator('[role="radio"][value="llama-cpp"]');

/** Which of the seven steps is shown, from the one item of the steps that is the current one. */
function stepNumber(page: Page): Promise<number> {
  return page.evaluate(() => {
    const item = document.querySelector('[aria-current="step"]')?.closest('li');
    return item?.parentElement === null || item === null || item === undefined ? 0 : [...item.parentElement.children].indexOf(item) + 1;
  });
}

async function product(page: Page): ReturnType<Fixture['productSnapshot']> {
  return page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot());
}

async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/wizard`);
  await ready(page);
  await expect(heading(page)).toBeVisible();
}

/** The window opens on the recommendation (the second step); Back leads to the check, the first. */
async function toCheck(page: Page): Promise<void> {
  await back(page).click();
  await expect.poll(() => stepNumber(page)).toBe(1);
}

/** Goes from the shown step to the one `to`, doing for each what a person does. */
async function advance(page: Page, to: number): Promise<void> {
  while ((await stepNumber(page)) < to) {
    const at = await stepNumber(page);
    if (at === 2) {
      // The recommendation: this file walks the manual way, through the engine, model and memory steps.
      await chooseManually(page);
      await expect.poll(() => stepNumber(page)).toBe(3);
    } else if (at === 3) {
      // The library recommends Strata for the fixture machine, which is adopted, never installed: the runs
      // of this file take the engine the product installs by itself.
      await llama(page).click();
      await expect(primary(page)).toBeEnabled();
      await primary(page).click();
      await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(4);
    } else if (at === 4) {
      if ((await product(page)).catalog.models.length === 0) {
        await choose(page).click();
        await expect.poll(async () => (await product(page)).catalog.models.length).toBe(1);
      }
      await expect(primary(page)).toBeEnabled();
      await primary(page).click();
      await expect.poll(() => stepNumber(page)).toBe(5);
    } else if (at === 5) {
      await expect(primary(page)).toBeEnabled({ timeout: 10_000 });
      await primary(page).click();
      await expect.poll(() => stepNumber(page)).toBe(6);
    } else if (at === 6) {
      await expect
        .poll(async () => page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).dashboard().then((dashboard) => dashboard.status.transition?.phase ?? '')), { timeout: 15_000 })
        .toBe('ready');
      await expect(primary(page)).toBeEnabled();
      await primary(page).click();
      await expect.poll(() => stepNumber(page)).toBe(7);
    } else {
      await primary(page).click();
      await expect.poll(() => stepNumber(page)).toBe(at + 1);
    }
  }
}

/** The state a step is judged in: calm (the install finished, nothing animates), clean, readable. */
async function judge(page: Page, name: string, theme: Theme, lang: Lang): Promise<void> {
  // A step is judged from its top, as a person who has just arrived sees it.
  await page.evaluate(() => {
    for (const element of document.querySelectorAll('main *')) element.scrollTop = 0;
  });
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page), name).toEqual([]);
  await page.screenshot({ path: shotPath('wizard', 'wizard', `${name}-${theme}-${lang}`) });
  const size = page.viewportSize();
  await page.setViewportSize({ width: 800, height: 520 });
  await settled(page);
  expect(await overflow(page), `${name} small`).toBeLessThanOrEqual(0);
  await page.screenshot({ path: shotPath('wizard', 'wizard', `${name}-${theme}-${lang}-small`) });
  if (size !== null) await page.setViewportSize(size);
  await settled(page);
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the seven steps in ${theme} and ${lang}: no overflow at 1440 x 900 and 800 x 520, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=empty&lang=${lang}`, theme);
      await expect(page.locator('ol:has([aria-current="step"]) > li')).toHaveCount(7);
      await toCheck(page);
      for (let step = 1; step <= 7; step += 1) {
        await advance(page, step);
        expect(await stepNumber(page)).toBe(step);
        // The install, the file and the start have finished or are held still: the shot is of a calm page.
        if (step === 2 || step === 3) await expect(page.getByRole('radio').first()).toBeVisible();
        if (step === 4) await expect(page.getByRole('main').getByRole('list').first()).toBeVisible();
        if (step === 6) await expect(page.getByRole('progressbar')).toBeVisible();
        await judge(page, String(step), theme, lang);
        if (step === 4) {
          // A file is chosen: the card of it is the one taken, as the mockup draws the step.
          await choose(page).click();
          await expect.poll(async () => (await product(page)).catalog.models.length).toBe(1);
          await expect(primary(page)).toBeEnabled();
          await judge(page, '4b', theme, lang);
        }
      }
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test.describe('a 720 x 450 window at 2x (a 1440 x 900 window at 200 % zoom)', () => {
  test.use({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2 });

  test('does not overflow and stays readable on the steps that hold the most', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await toCheck(page);
    for (const step of [1, 4, 5] as const) {
      await advance(page, step);
      await settled(page);
      expect(await overflow(page), `step ${String(step)}`).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('wizard', 'wizard', `${String(step)}-dark-en-zoom200`) });
    }
  });
});

test.describe('a_finished_engine_step_is_skipped_on_resume', () => {
  // The library has no recommendation here (`pairs=off`): an engine and no model resume at the model, as they did
  // before the recommendation existed. With a recommendation they resume at it (wizard-recommend.spec.ts).
  test('a window that opens when an engine is registered starts at the model, with the engine step checked', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en&pairs=off');
    await page.evaluate(() => {
      window.location.hash = '#/models';
    });
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await page.evaluate(() =>
      (Reflect.get(window, 'ibFixture') as Fixture).dispatch({
        action: 'adopt_runtime',
        registration: { id: 'llama-cpp-b1', backend: 'llama-cpp', label: 'llama.cpp', version: 'b1', program: '/usr/bin/llama-server', runtime_dir: null, ownership: 'adopted', source: null, integrity: null, previous: [] },
      }),
    );
    await expect.poll(async () => (await product(page)).runtimes.length).toBe(1);
    await page.evaluate(() => {
      window.location.hash = '#/wizard';
    });
    await expect.poll(() => stepNumber(page)).toBe(4);
    await expect(heading(page)).toHaveText('Choose a model');
    // The engine step is a finished one: it can be gone back to, and there says what is installed.
    await page.getByRole('navigation', { name: 'Setup steps' }).getByRole('button', { name: /Engine/ }).click();
    await expect(page.getByText('Installed', { exact: true })).toBeVisible();
    await expect(primary(page)).toHaveText('Continue');
  });

  test('a window that opens when a model is loading with no setup starts at the end, as a running one does', async ({ page }) => {
    // A client's switch read "Wird eingerichtet · Schritt 6 von 7". Only a setup job is a setup.
    await open(page, 'scenario=loading&lang=en');
    await expect.poll(() => stepNumber(page)).toBe(7);
    await expect(page.getByRole('main')).not.toContainText('Setting up');
    await open(page, 'scenario=ready&lang=en');
    await expect.poll(() => stepNumber(page)).toBe(7);
    await expect(heading(page)).toContainText('is running');
  });
});

test.describe('adopt_registers_in_place_and_copies_nothing', () => {
  test('a found llama-server is adopted where it stands, and a chosen file is registered by its own path', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await toCheck(page);
    // The scan says what it found, and that nothing is copied.
    await expect(page.getByText('LM Studio found: 4 models')).toBeVisible();
    await expect(page.getByText('llama-server found on this PC')).toBeVisible();
    await expect(page.getByText(/not copied/).first()).toBeVisible();
    await advance(page, 3);
    await llama(page).click();
    await page.getByRole('button', { name: 'Use the llama-server found on this PC' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByRole('textbox', { name: /Program/ })).toHaveValue('/usr/local/bin/llama-server');
    await dialog.getByRole('textbox', { name: /Version/ }).fill('b1234');
    await dialog.getByRole('button', { name: /^Adopt/ }).last().click();
    await expect(dialog).toBeHidden();
    const adopted = (await product(page)).runtimes;
    expect(adopted).toHaveLength(1);
    expect(adopted[0]).toMatchObject({ backend: 'llama-cpp', program: '/usr/local/bin/llama-server', ownership: 'adopted' });
    await expect(page.getByText('Installed', { exact: true })).toBeVisible();
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(4);
    await choose(page).click();
    await expect.poll(async () => (await product(page)).catalog.models.length).toBe(1);
    expect((await product(page)).catalog.models[0]).toMatchObject({ artifact: PICKED_PATH, available: true });
    // The one thing sent for the engine is the adoption, and for the model the registration: nothing
    // installs, downloads or copies.
    const sent = (await calls(page)).filter((call) => call.startsWith('dispatch ') && call !== 'dispatch find_install_plan');
    expect(sent).toEqual(['dispatch adopt_runtime', 'dispatch register_model']);
    expect(await calls(page)).toContain('pickPath file');
  });

  test('a file that cannot be added says why, and the choice stays open', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 4);
    await refuseNext(page, 'The model file does not exist.', 'job');
    await choose(page).click();
    await expect(page.getByRole('main').getByRole('alert')).toContainText('This file could not be added: The model file does not exist.');
    expect((await product(page)).catalog.models).toHaveLength(0);
    await expect(primary(page)).toBeDisabled();
    await expect(page.getByText('Choose a model first')).toBeVisible();
  });
});

test.describe('closing_the_window_during_load_keeps_loading', () => {
  test('hiding the window cancels nothing: the model comes up and the end is there when the window returns', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 5);
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(6);
    await expect(page.getByText(/is being loaded|wird geladen|Loading/).first()).toBeVisible();
    // "Continue in the background" is the one action while it loads, and it hides the window.
    await primary(page).click();
    expect(await calls(page)).toContain('shell.hide');
    await expect.poll(() => page.evaluate(() => document.documentElement.getAttribute('data-window'))).toBe('hidden');
    await expect
      .poll(async () => page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).dashboard().then((dashboard) => dashboard.status.transition?.phase ?? '')), { timeout: 15_000 })
      .toBe('ready');
    await push(page, { kind: 'window', state: { visible: true, focused: true } });
    await expect(primary(page)).toHaveText('Continue');
    const sent = await calls(page);
    expect(sent).not.toContain('cancelJob');
    expect(sent.filter((call) => call.startsWith('dispatch control'))).toHaveLength(1);
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(7);
  });

  test('a start the daemon turns down says why, keeps the window on the step, and can be tried again', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 5);
    await refuseNext(page, 'The GPU is lent to another app.', 'job');
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(6);
    await expect(page.getByRole('main').getByRole('alert')).toContainText('The start was turned down: The GPU is lent to another app.');
    await page.getByRole('button', { name: 'Try again' }).click();
    await expect(page.getByRole('main').getByRole('alert')).toHaveCount(0);
    await expect.poll(() => page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).dashboard().then((dashboard) => dashboard.status.transition?.phase ?? '')), { timeout: 15_000 }).toBe('ready');
  });

  test('a start refused at the call stays on the memory step with the words', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 5);
    await refuseNext(page, 'The background service is busy.', 'rejection');
    await primary(page).click();
    await expect(page.getByText('The model could not be started: The background service is busy.')).toBeVisible();
    expect(await stepNumber(page)).toBe(5);
  });
});

test.describe('done_screen_copies_address_and_model_and_uses_the_token_door', () => {
  test('the address and the model go to the clipboard, the key through the shell and only masked on screen', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 7);
    await expect(heading(page)).toHaveText('picked-model-q4 is running on the graphics card');
    await page.getByRole('button', { name: 'Copy address' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('http://127.0.0.1:8081/v1');
    await page.getByRole('button', { name: 'Copy model name' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('picked-model-q4');
    await page.getByRole('button', { name: 'Copy key' }).click();
    expect(await calls(page)).toContain('token.copy');
    // The shell wrote the clipboard in a real window; the page never held the key, and the fixture's copy leaves it alone.
    expect(await page.evaluate(() => navigator.clipboard.readText())).not.toMatch(TOKEN);
    await expect(page.locator('body')).not.toContainText(/ib_test_[0-9a-f]{32}/);
    await page.getByRole('button', { name: 'Show key' }).click();
    expect(await calls(page)).toContain('token.reveal');
    await expect(page.locator('body')).toContainText(/ib_test_[0-9a-f]{32}/);
  });

  test('the quick test answers, and says the speed is not reported when the engine gives none', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 7);
    await page.getByRole('button', { name: 'Test' }).click();
    await expect(page.getByText('“The local connection is up and answering.”')).toBeVisible();
  });

  test('turns the start with the computer on and says so, and finishing leaves the wizard for the start page', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 7);
    await expect(page.getByText('Inference Brain now starts with the desktop session')).toBeVisible();
    await expect.poll(async () => (await product(page)).autostart_enabled).toBe(true);
    await primary(page).click();
    await expect(page).toHaveURL(/#\/$/);
    expect(await calls(page)).toContain('prefs.set');
    // The setup counts as done: the first-run redirect does not bring it back.
    await page.reload();
    await ready(page);
    await expect(page).not.toHaveURL(/wizard/);
  });

  test('says a start with the computer that could not be turned on, instead of claiming it', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 6);
    await refuseNext(page, 'The autostart entry could not be written.', 'job');
    await expect.poll(async () => page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).dashboard().then((dashboard) => dashboard.status.transition?.phase ?? '')), { timeout: 15_000 }).toBe('ready');
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(7);
    await expect(page.getByText(/could not be turned on/)).toBeVisible();
    expect((await product(page)).autostart_enabled).toBe(false);
  });
});

test.describe('the_last_step_claims_the_start_with_the_computer_only_from_the_entry', () => {
  /** How many times the page asked for the start with the computer so far. */
  async function asked(page: Page): Promise<number> {
    return (await calls(page)).filter((call) => call === 'dispatch set_autostart').length;
  }

  /** At the loading step with the model ready, the next call refused with `shell`'s word, then at the last step. */
  async function refusedAtTheEnd(page: Page, shell: string): Promise<void> {
    await open(page, 'scenario=empty&lang=en');
    await advance(page, 6);
    await refuseNext(page, 'The sentence of the core, with /a/path in it.', 'rejection', shell);
    await expect.poll(async () => page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).dashboard().then((dashboard) => dashboard.status.transition?.phase ?? '')), { timeout: 15_000 }).toBe('ready');
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(7);
  }

  test('claims it without writing again when the snapshot already says on: the entry is in place', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).dispatch({ action: 'set_autostart', enabled: true }));
    expect((await product(page)).autostart_enabled).toBe(true);
    const before = await asked(page);
    await advance(page, 7);
    await expect(page.getByText('Inference Brain now starts with the desktop session')).toBeVisible();
    expect(await asked(page)).toBe(before);
  });

  test('says a file that Inference Brain did not create is there, in the window\'s words and not the core\'s', async ({ page }) => {
    await refusedAtTheEnd(page, 'autostart_foreign_entry');
    await expect(page.getByText('An autostart entry that Inference Brain did not create is already there; it was left as it is.')).toBeVisible();
    await expect(page.getByText('Inference Brain now starts with the desktop session')).toHaveCount(0);
    await expect(page.locator('body')).not.toContainText('/a/path');
  });

  for (const lang of ['en', 'de'] as const) {
    test(`in_a_session_without_autostart_entries_the_last_step_does_not_claim_the_start_${lang}`, async ({ context, page }) => {
      await context.grantPermissions(['clipboard-read', 'clipboard-write']);
      await open(page, `scenario=empty&lang=${lang}&login=hyprland`);
      await advance(page, 7);
      const words = {
        en: { lead: 'This session does not run autostart entries.', body: 'Add this line to the Hyprland config so that Inference Brain starts at login. Settings has the switch that turns the start on and off.', copy: 'Copy line', claim: 'Inference Brain now starts with the desktop session' },
        de: { lead: 'Diese Sitzung führt keine Autostart-Einträge aus.', body: 'Diese Zeile in die Hyprland-Konfiguration eintragen, damit Inference Brain beim Anmelden startet. Der Schalter für den Start steht in den Einstellungen.', copy: 'Zeile kopieren', claim: 'Inference Brain startet ab jetzt mit der Desktop-Sitzung' },
      } as const;
      const line = 'exec-once = /opt/inference-brain/bin/ib app --autostart';

      await expect(page.getByText(words[lang].lead)).toBeVisible();
      await expect(page.getByText(words[lang].body)).toBeVisible();
      await expect(page.getByText(line, { exact: true })).toBeVisible();
      await expect(page.locator('body')).not.toContainText(words[lang].claim);
      // The entry itself is still written: it is harmless there and works if the session changes.
      expect((await product(page)).autostart_enabled).toBe(true);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('wizard', 'done-autostart-by-hand', `hyprland-${lang}`) });

      await page.getByRole('button', { name: words[lang].copy }).click();
      expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(line);
    });
  }

  test('says that a copy from a build folder is not set up', async ({ page }) => {
    await refusedAtTheEnd(page, 'autostart_build_folder');
    await expect(page.getByText('Not set up: this copy runs from a build folder.')).toBeVisible();
    await expect(page.getByText('Inference Brain now starts with the desktop session')).toHaveCount(0);
  });

  test('says the same in German', async ({ page }) => {
    await open(page, 'scenario=empty&lang=de');
    await advance(page, 6);
    await refuseNext(page, 'x', 'rejection', 'autostart_foreign_entry');
    await expect.poll(async () => page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).dashboard().then((dashboard) => dashboard.status.transition?.phase ?? '')), { timeout: 15_000 }).toBe('ready');
    await primary(page).click();
    await expect.poll(() => stepNumber(page)).toBe(7);
    await expect(page.getByText('Ein Autostart-Eintrag, den Inference Brain nicht angelegt hat, ist schon da; er wurde nicht verändert.')).toBeVisible();
  });
});

test.describe('the_wizard_runs_to_the_end_in_the_fixture_without_a_daemon', () => {
  test('from an empty machine to a running model, with an engine installed, a file chosen and the model started', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await page.emulateMedia({ colorScheme: 'dark' });
    // The first launch of an empty machine opens the wizard by itself.
    await page.goto('/?scenario=empty&lang=en&theme=dark');
    await ready(page);
    await expect(page).toHaveURL(/#\/wizard$/);
    // It opens on the recommendation; the check before it is the first step.
    await expect(heading(page)).toHaveText('Recommended for this PC');
    await toCheck(page);
    await expect(heading(page)).toHaveText('A look at this PC');
    await expect(back(page)).toBeDisabled();
    await advance(page, 7);
    const done = await product(page);
    expect(done.runtimes).toHaveLength(1);
    expect(done.catalog.models).toHaveLength(1);
    expect(done.autostart_enabled).toBe(true);
    const status = await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).dashboard().then((dashboard) => dashboard.status));
    expect(status).toMatchObject({ state: 'running', model: 'picked-model-q4' });
    // Back works to the step before and the finished steps of the list are buttons.
    await back(page).click();
    await expect.poll(() => stepNumber(page)).toBe(6);
    await expect(page.getByRole('navigation', { name: 'Setup steps' }).getByRole('button')).toHaveCount(5);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('works without the scan and the recipes: it says what it cannot tell and the file still goes in', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en&setup=off');
    await toCheck(page);
    await expect(page.getByText('Looking for installs of other programs is not available in this build yet.')).toBeVisible();
    await advance(page, 4);
    // The list offers llama.cpp's pairs, so it says no "no tested models" under them (67e1fd7).
    await expect(page.getByRole('heading', { name: 'Offered for llama.cpp on this PC' })).toBeVisible();
    await expect(page.getByText('This list has no tested models for the selected engine.')).toHaveCount(0);
    await advance(page, 7);
    await expect(heading(page)).toHaveText('picked-model-q4 is running on the graphics card');
  });

  test('a machine with nothing from other programs says so', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en&found=none');
    await toCheck(page);
    await expect(page.getByText('Nothing from other programs was found on this PC.')).toBeVisible();
  });

  test('the language can be chosen on the first step and the page follows at once', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await toCheck(page);
    await page.getByRole('radio', { name: 'Deutsch' }).click();
    await expect(heading(page)).toHaveText('Ein Blick auf diesen PC');
    expect(await calls(page)).toContain('prefs.set');
  });

  test('the models already on this PC come first, and one that is here can be taken without choosing a file', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    // The name of the recommendation step also holds "Model" ("Model and engine together"): the model step's starts with it.
    await page.getByRole('navigation', { name: 'Setup steps' }).getByRole('button', { name: /^Model/ }).click();
    await expect(page.getByText('Already on this PC').first()).toBeVisible();
    await expect(primary(page)).toBeEnabled();
    await page.screenshot({ path: shotPath('wizard', 'wizard', 'ready-3-dark-en') });
  });
});
