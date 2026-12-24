import { expect, test, type Locator, type Page } from '@playwright/test';

import type { ControlAction, Dashboard, IbEvent, ProductAction, ProductSnapshot } from '../src/api/types.ts';
import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The model page, Simple view: structure is asserted, screenshots go to
// target/desktop-shots/model-detail/ for the visual protocol (`pnpm compare model-detail-simple ready dark`):
// `model-detail-simple-<scenario>-<theme>-<lang>.png` at 1440 x 900, `-small` (800 x 520), `-zoom200` (a
// 720 x 450 window at 2x). The scenario `ready` is the page with a change staged, the way the mockup's
// default shot is; `clean` is the page as it opens; `nofit` is the page on a smaller card (`?gpu=24`).

type Theme = (typeof THEMES)[number];

const MODEL = 'aster-35b-a3b';
const SHOT = 'model-detail-simple';

/** Opens the model page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string, theme: Theme = 'dark', key: string = MODEL): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/models/${key}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await rested(page);
}

/** A wait until the preview behind the rail has answered. */
async function rested(page: Page): Promise<void> {
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

const slider = (page: Page): Locator => page.getByRole('slider');
const bar = (page: Page): Locator => page.locator('#md-bar');
/** The primary button of the bar: the last of its buttons, whatever it says in the language of the page. */
const applyButton = (page: Page): Locator => bar(page).getByRole('button').last();
const preset = (page: Page): Locator => page.locator('#md-preset');
const thinking = (page: Page): Locator => page.locator('#md-thinking');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');
const alerts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('alert');
const verdict = (page: Page): Locator =>
  page.locator('[aria-labelledby="md-rail-title"]').locator('b').filter({ hasText: /^(Fits|Tight|Does not fit|Cannot tell yet)$/ });

/** Moves the memory slider by keys; the stops are 4K 8K 16K 32K 64K 128K 200K 256K. */
async function memory(page: Page, ...keys: string[]): Promise<void> {
  await slider(page).focus();
  for (const key of keys) await page.keyboard.press(key);
  await rested(page);
}

/** Stages the change the mockup's default shot shows: more memory than runs, and the Balanced preset. */
async function stage(page: Page): Promise<void> {
  await memory(page, 'ArrowLeft');
  // Quality, Balanced, Speed: the second is the middle one in every language.
  await preset(page).getByRole('radio').nth(1).click();
  await rested(page);
}

function refuseDispatchOf(page: Page, kind: string, words: string): Promise<void> {
  return page.evaluate(
    ({ wanted, message }) => {
      const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: { action: string }) => Promise<string> };
      const original = api.dispatch.bind(api);
      api.dispatch = (action) => (action.action === wanted ? Promise.reject(new Error(message)) : original(action));
    },
    { wanted: kind, message: words },
  );
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the page in ${theme} and ${lang}: clean, then a change staged, then a card too small; no overflow, no problem`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=resident&lang=${lang}`, theme);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath('model-detail', SHOT, `clean-${theme}-${lang}`) });

      await stage(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath('model-detail', SHOT, `ready-${theme}-${lang}`) });

      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await expect(applyButton(page)).toBeInViewport();
      await page.screenshot({ path: shotPath('model-detail', SHOT, `ready-${theme}-${lang}-small`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test(`the page on a card that is too small in ${theme} and ${lang}: no overflow, no problem`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=resident&lang=${lang}&gpu=24`, theme);
      // A preset the card does not hold is locked, so the change is staged where it fits and then outgrown.
      await memory(page, 'Home');
      await preset(page).getByRole('radio').first().click();
      await memory(page, 'End');
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath('model-detail', SHOT, `nofit-${theme}-${lang}`) });
      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('model-detail', SHOT, `nofit-${theme}-${lang}-small`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('a 720 x 450 window at 200 % zoom does not overflow', async ({ browser, baseURL }) => {
  const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2, baseURL });
  const page = await context.newPage();
  await open(page, 'scenario=resident&lang=en');
  await stage(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath('model-detail', SHOT, 'ready-dark-en-zoom200') });
  await context.close();
});

test.describe('the memory slider', () => {
  test('moves by keys, says the plain consequence, and the rail follows the preview', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '256K tokens');
    await expect(page.getByText('About 197,000 words per request, a whole book.')).toBeVisible();

    await memory(page, 'ArrowLeft');
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '200K tokens');
    await expect(page.getByText(/About 154,000 words per request, a whole book\. Running with 256K now\./)).toBeVisible();

    await memory(page, 'Home');
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '4K tokens');
    await expect(page.getByText(/About 3,000 words per request, a short chat\./)).toBeVisible();
    await memory(page, 'End');
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '256K tokens');
  });

  test('rail_matches_the_preview_numbers', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    const card = page.locator('[aria-labelledby="md-rail-title"]');
    for (const [key, tokens] of [['ArrowLeft', 204_800], ['ArrowLeft', 131_072], ['Home', 4096]] as const) {
      await memory(page, key);
      const answer = await page.evaluate(
        async (value) => {
          const api = Reflect.get(window, 'ibFixture') as {
            preview: (model: string, edits: unknown[]) => Promise<{ estimate: { total_mib: number; kv_mib: number | null; weights_mib: number } }>;
          };
          return (await api.preview('aster-35b-a3b', [{ field: 'context_per_slot', value: String(value) }])).estimate;
        },
        tokens,
      );
      expect(answer.kv_mib).toBe(Math.floor(tokens / 64));
      await expect(card.getByRole('img', { name: /GPU memory, estimated/ })).toHaveAttribute('aria-label', new RegExp(`estimated ${(answer.total_mib / 1024).toFixed(1)}`));
      await expect(card).toContainText((answer.total_mib / 1024).toFixed(1));
      // The first legend is the card's; the system memory row has a model part of its own.
      await expect(card.locator('ul').first().locator('li', { hasText: 'Model' })).toContainText((answer.weights_mib / 1024).toFixed(1));
      await expect(card.locator('li', { hasText: /^Memory/ })).toContainText((Number(answer.kv_mib) / 1024).toFixed(1));
    }
  });

  test('slider_drag_uses_debounced_preview_and_commits_on_release', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    const thumb = await slider(page).boundingBox();
    expect(thumb).not.toBeNull();
    if (thumb === null) return;
    const track = page.getByRole('main').locator('[data-orientation="horizontal"]').first();
    const box = await track.boundingBox();
    expect(box).not.toBeNull();
    if (box === null) return;
    const before = (await calls(page)).filter((call) => call.startsWith('preview')).length;
    await page.mouse.move(thumb.x + thumb.width / 2, thumb.y + thumb.height / 2);
    await page.mouse.down();
    // A fast drag across every stop: many moves, no rest.
    for (let step = 0; step <= 20; step += 1) await page.mouse.move(box.x + box.width * (1 - step / 20) * 0.98, thumb.y + thumb.height / 2);
    const during = (await calls(page)).filter((call) => call.startsWith('preview')).length - before;
    expect(during).toBeLessThanOrEqual(1);
    await page.mouse.move(box.x + box.width * 0.5, thumb.y + thumb.height / 2);
    await page.mouse.up();
    await rested(page);
    const after = (await calls(page)).filter((call) => call.startsWith('preview')).length - before;
    // One look for the drag, plus the look the release asks for: far fewer than the moves.
    expect(after).toBeLessThanOrEqual(3);
    expect(after).toBeGreaterThanOrEqual(1);
    const value = await slider(page).getAttribute('aria-valuetext');
    expect(value).toMatch(/K tokens$/);
    await expect(verdict(page)).toBeVisible();
  });

  test('a running launch has a dot on its stop, and a model that does not run has none', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await expect(page.getByText('with 256K memory')).toBeVisible();
    await open(page, 'scenario=resident&lang=en', 'dark', 'borealis-27b');
    await expect(page.getByText(/with .* memory/)).toHaveCount(0);
    await expect(page.getByText(/Running with/)).toHaveCount(0);
  });
});

test.describe('the choices', () => {
  test('a preset, the picture reader and thinking are staged and named in the bar', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&vision=on');
    await expect(preset(page).getByRole('radio', { checked: true })).toHaveCount(0);
    await expect(page.getByText('No preset: the engine’s own values')).toBeVisible();
    await preset(page).getByRole('radio', { name: 'Speed' }).click();
    await page.getByRole('switch', { name: 'Understand images' }).click();
    await thinking(page).getByRole('radio', { name: 'Short' }).click();
    await rested(page);
    await expect(bar(page)).toContainText('Preset → Speed');
    await expect(bar(page)).toContainText('Images off');
    await expect(bar(page)).toContainText('Thinking → Short');
    await expect(page.getByText('Like Balanced, but it looks further ahead. The fastest.')).toBeVisible();

    await bar(page).getByRole('button', { name: 'Discard' }).click();
    await expect(bar(page)).toContainText('Running with these settings');
    await expect(page.getByRole('switch', { name: 'Understand images' })).toBeChecked();
    await expect(preset(page).getByRole('radio', { checked: true })).toHaveCount(0);
  });

  test('radio groups answer the arrow keys and a switch the space key', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&vision=on');
    await preset(page).getByRole('radio').first().focus();
    // A key held for a moment, like a person's: Radix chooses the item that arrow focus lands on.
    await page.keyboard.press('ArrowRight', { delay: 60 });
    await expect(preset(page).getByRole('radio', { name: 'Balanced' })).toBeChecked();
    await page.getByRole('switch', { name: 'Understand images' }).focus();
    await page.keyboard.press('Space');
    await expect(page.getByRole('switch', { name: 'Understand images' })).not.toBeChecked();
  });

  test('an engine without the knobs offers no preset and says which it lacks, an engine that decides about images has no switch', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en', 'dark', 'cinder-27b-awq');
    for (const option of ['Quality', 'Balanced', 'Speed']) await expect(preset(page).getByRole('radio', { name: option })).toBeDisabled();
    await expect(page.getByText('This engine does not offer them in that form, so the presets are not available here.', { exact: false })).toBeVisible();
    // vLLM decides by the model whether it reads images: there is no switch to offer.
    await expect(page.getByRole('switch', { name: 'Understand images' })).toHaveCount(0);
    await expect(page.getByText('No switch: this engine decides by the model whether it reads images.')).toBeVisible();
    // A row with no capability words whose folder says nothing is not known not to think.
    await expect(page.getByText('This model does not think before answering.')).toHaveCount(0);
  });

  test('the DE page says the same in German', async ({ page }) => {
    await open(page, 'scenario=resident&lang=de');
    await expect(page.getByRole('radiogroup', { name: 'Voreinstellung' })).toBeVisible();
    await expect(page.getByRole('switch', { name: 'Bilder verstehen' })).toBeVisible();
    await expect(page.getByRole('radiogroup', { name: 'Nachdenken' })).toBeVisible();
    await expect(page.getByRole('tab', { name: 'Einfach' })).toBeVisible();
  });
});

test.describe('does not fit', () => {
  test('nofit_disables_apply_and_names_why: the verdict, the reason in the bar, two ways out', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&gpu=24');
    await memory(page, 'End');
    await thinking(page).getByRole('radio', { name: 'Off' }).click();
    await rested(page);
    await expect(verdict(page)).toHaveText('Does not fit');
    await expect(bar(page)).toContainText('Does not fit on the GPU.');
    await expect(bar(page)).toContainText('Lower the memory or move parts to system memory.');
    await expect(applyButton(page)).toBeDisabled();
    await expect(page.getByRole('group', { name: 'Ways out' }).getByRole('button')).toHaveCount(2);

    await page.getByRole('button', { name: 'Memory to 32K' }).click();
    await rested(page);
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '32K tokens');
    await expect(verdict(page)).toHaveText('Fits');
    await expect(applyButton(page)).toBeEnabled();
  });

  test('moving the rest to system memory is a toggle, and the verdict then says it cannot tell', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en&gpu=24');
    await memory(page, 'End');
    await thinking(page).getByRole('radio', { name: 'Off' }).click();
    await rested(page);
    const rest = page.getByRole('button', { name: 'Move the rest to system memory' });
    await rest.click();
    await rested(page);
    await expect(verdict(page)).toHaveText('Cannot tell yet');
    await expect(page.getByText(/No estimate: part of the model sits in system memory/).first()).toBeVisible();
    await expect(bar(page)).toContainText('The rest goes to system memory');
    const done = page.getByRole('button', { name: 'The rest goes to system memory' });
    await expect(done).toHaveAttribute('aria-pressed', 'true');
    await done.click();
    await rested(page);
    await expect(verdict(page)).toHaveText('Does not fit');
  });

  test('a model that cannot fit at any memory offers no memory fix', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en', 'dark', 'fjord-120b');
    await expect(verdict(page)).toHaveText('Does not fit');
    await expect(page.getByRole('button', { name: /^Memory to / })).toHaveCount(0);
  });
});

test.describe('apply', () => {
  test('saves the edit, then restarts the model, and follows the job to the end', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await memory(page, 'ArrowLeft', 'ArrowLeft');
    await expect(bar(page)).toContainText('Memory 256K → 128K');
    await expect(bar(page)).toContainText('restart about 8 s');
    await expect(bar(page)).toContainText('memory is saved first');
    await applyButton(page).click();
    await expect(applyButton(page)).toBeDisabled();
    await expect(page.getByRole('status').filter({ hasText: 'Loading' }).first()).toBeAttached();
    await expect(toasts(page).filter({ hasText: 'Settings applied' })).toBeVisible({ timeout: 10_000 });
    expect(await calls(page)).toEqual(expect.arrayContaining(['dispatch edit_model', 'dispatch control']));
    await expect(bar(page)).toContainText('Running with these settings');
    await expect(page.getByText('with 128K memory')).toBeVisible();
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '128K tokens');
    await rested(page);
  });

  for (const when of ['before-save', 'after-edit', 'at-restart'] as const) {
    test(`an external model switch ${when} keeps the other model running and saves the edited row`, async ({ page }) => {
      await open(page, 'scenario=resident&lang=en');
      await memory(page, 'ArrowLeft');
      await expect(applyButton(page)).toHaveText('Apply and restart');
      await page.evaluate(async ({ when }) => {
        const api = Reflect.get(window, 'ibFixture') as {
          dashboard(): Promise<Dashboard>;
          dispatch(action: ProductAction): Promise<string>;
          push(event: IbEvent): void;
        };
        const controls: ControlAction[] = [];
        Reflect.set(window, 'editorControls', controls);
        const switchAway = async (): Promise<void> => {
          const dashboard = await api.dashboard();
          api.push({ kind: 'dashboard', dashboard: { ...dashboard, status: { ...dashboard.status, model: 'borealis-27b', transition: null } } });
        };
        if (when === 'before-save') await switchAway();
        const dispatch = api.dispatch.bind(api);
        api.dispatch = async (action) => {
          if (action.action === 'control') {
            controls.push(action.command);
            if (when === 'at-restart') await switchAway();
          }
          const id = await dispatch(action);
          if (when === 'after-edit' && action.action === 'edit_model') await switchAway();
          return id;
        };
      }, { when });
      if (when === 'before-save') {
        await expect(bar(page)).toContainText('used at the next start of this model');
        await expect(applyButton(page)).toHaveText('Save');
      }
      await applyButton(page).click();
      await expect(toasts(page).filter({ hasText: 'Settings saved' })).toBeVisible();
      const outcome = await page.evaluate(async (key) => {
        const api = Reflect.get(window, 'ibFixture') as { dashboard(): Promise<Dashboard>; productSnapshot(): Promise<ProductSnapshot> };
        const product = await api.productSnapshot();
        return {
          model: (await api.dashboard()).status.model,
          context: product.catalog.models.find((row) => row.key === key)?.fields.context,
          controls: Reflect.get(window, 'editorControls') as ControlAction[],
        };
      }, MODEL);
      expect(outcome).toEqual({
        model: 'borealis-27b', context: 204800,
        controls: when === 'at-restart' ? [{ action: 'restart_if_current', model: MODEL }] : [],
      });
    });
  }

  test('a model that does not run is saved and not restarted, and the bar says when it is used', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en', 'dark', 'borealis-27b');
    await expect(page.getByText('Not loaded')).toBeVisible();
    await expect(page.getByRole('main').getByRole('button', { name: 'Unload' })).toHaveCount(0);
    await memory(page, 'ArrowLeft');
    await expect(bar(page)).toContainText('used at the next start of this model');
    await applyButton(page).click();
    await expect(toasts(page).filter({ hasText: 'Settings saved' })).toBeVisible();
    const done = await calls(page);
    expect(done).toContain('dispatch edit_model');
    expect(done).not.toContain('dispatch control');
  });

  test('a refused save keeps what was chosen and shows the daemon’s words', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await memory(page, 'ArrowLeft');
    await refuseNext(page, 'The catalog is read-only.', 'job');
    await applyButton(page).click();
    await expect(page.getByRole('alert').filter({ hasText: 'The settings were not saved: The catalog is read-only.' })).toBeVisible();
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '200K tokens');
    await expect(applyButton(page)).toBeEnabled();
    expect(await calls(page)).not.toContain('dispatch control');
  });

  test('a restart that loads the fallback reports which model runs and keeps the saved edit', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await memory(page, 'ArrowLeft');
    await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as {
        dashboard(): Promise<Dashboard>;
        productSnapshot(): Promise<ProductSnapshot>;
        dispatch(action: ProductAction): Promise<string>;
        push(event: IbEvent): void;
      };
      const dispatch = api.dispatch.bind(api);
      api.dispatch = async (action) => {
        if (action.action !== 'control' || action.command.action !== 'restart_if_current') return dispatch(action);
        const dashboard = await api.dashboard();
        api.push({ kind: 'dashboard', dashboard: { ...dashboard, status: { ...dashboard.status, model: 'borealis-27b', transition: null } } });
        const product = await api.productSnapshot();
        const id = 'restart-using-fallback';
        const previous = product.jobs.find((job) => job.status === 'succeeded');
        if (!previous) throw new Error('the edit job is missing');
        api.push({ kind: 'product', snapshot: { ...product, jobs: [...product.jobs, {
          ...previous, id, result: { ok: true, requested_model: action.command.model, active_model: 'borealis-27b', fallback_cause: 'backend failed to load' },
        }] } });
        return id;
      };
    });
    await applyButton(page).click();
    await expect(bar(page)).toContainText('Saved, but the restart did not happen');
    await expect(bar(page)).toContainText('The fallback model borealis-27b is running. backend failed to load');
    await expect(toasts(page).filter({ hasText: 'Settings applied' })).toHaveCount(0);
    const saved = await page.evaluate(async (key) => {
      const api = Reflect.get(window, 'ibFixture') as { productSnapshot(): Promise<ProductSnapshot> };
      return (await api.productSnapshot()).catalog.models.find((row) => row.key === key)?.fields.context;
    }, MODEL);
    expect(saved).toBe(204800);
  });

  test('a refused restart says the settings are saved', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await memory(page, 'ArrowLeft');
    await refuseDispatchOf(page, 'control', 'The GPU is lent to another app.');
    await applyButton(page).click();
    await expect(page.getByRole('alert').filter({ hasText: 'Saved, but the restart did not happen: The GPU is lent to another app.' })).toBeVisible();
    expect(await calls(page)).toContain('dispatch edit_model');
  });

  test('apply_with_lift_required_opens_the_diff_first', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en', 'dark', 'gale-code-24b');
    await preset(page).getByRole('radio', { name: 'Balanced' }).click();
    await rested(page);
    await applyButton(page).click();
    const dialog = page.getByRole('dialog', { name: 'The arguments of this model change once' });
    await expect(dialog).toBeVisible();
    expect(await calls(page)).not.toContain('dispatch edit_model');
    const before = dialog.getByRole('group', { name: 'Before' });
    await expect(before).toContainText('--jinja');
    await expect(before.locator('s')).toHaveText([/-ctk q8_0/, /-ctv q8_0/]);
    await expect(dialog.getByRole('group', { name: 'After' })).toContainText('--jinja');
    await expect(dialog).toContainText('Speed history of this launch');
    // the dialog is still fading in: axe reads the contrast of what has settled
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: shotPath('model-detail', SHOT, 'lift-dark-en') });

    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog).toBeHidden();
    expect(await calls(page)).not.toContain('dispatch edit_model');
    await expect(bar(page)).toContainText('Preset → Balanced');

    await applyButton(page).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Save' }).click();
    await expect(toasts(page).filter({ hasText: 'Settings saved' })).toBeVisible();
    expect(await calls(page)).toContain('dispatch edit_model');
  });

  test('Unload stops the running model, and a refusal shows its words', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await refuseNext(page, 'A request is still running.', 'job');
    await page.getByRole('main').getByRole('button', { name: 'Unload' }).click();
    await expect(alerts(page).filter({ hasText: 'could not be unloaded' })).toBeVisible();
    await page.getByRole('main').getByRole('button', { name: 'Unload' }).click();
    await expect(page.getByText('Not loaded')).toBeVisible();
    await expect(page.getByRole('main').getByRole('button', { name: 'Unload' })).toHaveCount(0);
  });
});

test.describe('restart_estimate_text_comes_from_the_daemon_not_a_constant', () => {
  test('is how long the last start took, and follows what the daemon says now', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await memory(page, 'ArrowLeft');
    await expect(bar(page)).toContainText('restart about 8 s');
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { dashboard: () => Promise<{ status: { startup: { ready_ms: number } } }>; push: (event: unknown) => void };
      const dashboard = await api.dashboard();
      dashboard.status.startup.ready_ms = 35_000;
      api.push({ kind: 'dashboard', dashboard });
    });
    await expect(bar(page)).toContainText('restart about 35 s');
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { dashboard: () => Promise<{ status: { startup: { ready_ms: number | null } } }>; push: (event: unknown) => void };
      const dashboard = await api.dashboard();
      dashboard.status.startup.ready_ms = null;
      api.push({ kind: 'dashboard', dashboard });
    });
    await expect(bar(page)).toContainText('restart time not known yet');
  });
});

test.describe('the Simple and Expert switch', () => {
  test('the_switch_is_global_and_persisted: it sets the one preference the other screens read', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await expect(page.getByRole('tab', { name: 'Simple' })).toHaveAttribute('aria-selected', 'true');
    await page.getByRole('tab', { name: 'Expert' }).click();
    await expect(page.getByRole('tab', { name: 'Expert' })).toHaveAttribute('aria-selected', 'true');
    expect(await calls(page)).toContain('prefs.set');
    const saved = await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { prefs: { get: () => Promise<{ mode: string }> } };
      return (await api.prefs.get()).mode;
    });
    expect(saved).toBe('expert');
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('link', { name: 'Settings' }).click();
    await expect(page.getByRole('tab', { name: 'Expert' })).toHaveAttribute('aria-selected', 'true');
    await page.getByRole('navigation', { name: 'Sections' }).getByRole('link', { name: 'Models' }).click();
    await page.getByRole('main').getByRole('button', { name: /Aster 35B-A3B/ }).first().click();
    await expect(page.getByRole('tab', { name: 'Expert' })).toHaveAttribute('aria-selected', 'true');
  });

  test('expert_leads_the_page_and_preserves_simple_control_sizes_and_order', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    const ids = ['md-context', 'md-preset', 'md-vision', 'md-thinking'];
    const boxes = async (): Promise<(Awaited<ReturnType<Locator['boundingBox']>>)[]> =>
      Promise.all(ids.map((id) => page.locator(`#${id}`).boundingBox()));
    const simple = await boxes();
    expect(simple.every((box) => box !== null)).toBe(true);
    // The controls are in the order of the page, one under the other.
    const tops = simple.map((box) => box?.y ?? 0);
    expect([...tops].sort((a, b) => a - b)).toEqual(tops);

    await page.getByRole('tab', { name: 'Expert' }).click();
    await expect(page.getByRole('region', { name: 'Expert' })).toBeVisible();
    const advanced = await boxes();
    expect(advanced.map((box) => box === null ? null : { x: box.x, width: box.width, height: box.height }))
      .toEqual(simple.map((box) => box === null ? null : { x: box.x, width: box.width, height: box.height }));
    const advancedTops = advanced.map((box) => box?.y ?? 0);
    expect([...advancedTops].sort((a, b) => a - b)).toEqual(advancedTops);
    // The section grows while its reads answer, so it and the first control are measured in one frame.
    const leads = await page.getByRole('region', { name: 'Expert' }).evaluate((expert, first) => {
      const control = document.getElementById(first);
      return control !== null && expert.getBoundingClientRect().bottom < control.getBoundingClientRect().top;
    }, ids[0] ?? '');
    expect(leads).toBe(true);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
  });
});

test.describe('the states around the page', () => {
  test('a model that is not in the catalog says so and leads back to the list', async ({ page }) => {
    await page.goto('/?scenario=resident&lang=en&theme=dark#/models/nobody');
    await ready(page);
    await expect(page.getByText('This model is not in the catalog')).toBeVisible();
    await page.getByRole('button', { name: 'Back to models' }).click();
    await expect(page.getByRole('heading', { name: 'Models', level: 1 })).toBeVisible();
  });

  test('without a daemon the page waits and says so, not an endless spinner', async ({ page }) => {
    await page.goto(`/?scenario=daemon-gone&lang=en&theme=dark#/models/${MODEL}`);
    await ready(page);
    await expect(page.getByText('The model page opens when the background service answers.')).toBeVisible();
  });

  test('the rail says it has no estimate when the preview was refused, and apply waits', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as { preview: () => Promise<never> };
      api.preview = () => Promise.reject(new Error('the catalog cannot be read'));
    });
    await memory(page, 'ArrowLeft');
    await expect(page.getByText('No estimate: the catalog cannot be read')).toBeVisible();
    await expect(applyButton(page)).toBeDisabled();
  });
});

// --- the electricity cost of a model (en2c) ----------------------------------------------------------

test.describe('the electricity cost card', () => {
  const cost = (page: Page): Locator => page.locator('[data-cost-card]');

  test('shows the daemon\'s cost of a million answer tokens, its basis and how much of it was measured, as an estimate', async ({ page }) => {
    await open(page, 'scenario=resident');

    await expect(cost(page)).toBeVisible();
    await expect(cost(page).getByText('Electricity cost')).toBeVisible();
    await expect(cost(page).getByText('Estimate', { exact: true })).toBeVisible();
    await expect(cost(page).locator('[data-rate]')).toHaveText('€0.42 per 1M answer tokens');
    await expect(cost(page)).toContainText('CPU and GPU · 94% measured');
    await expect(cost(page)).toContainText('Only the time spent answering counts, at the current price.');
    // it sits in the aside, under the estimate of the memory and above the file
    const rail = await page.locator('[aria-labelledby="md-rail-title"]').boundingBox();
    const card = await cost(page).boundingBox();
    const file = await page.locator('[aria-label="File"]').boundingBox();
    if (rail === null || card === null || file === null) throw new Error('a card has no box');
    expect(rail.y).toBeLessThan(card.y);
    expect(card.y).toBeLessThan(file.y);
  });

  test('says GPU only and the qualifiers of a rate that rests on part of the answers', async ({ page }) => {
    await open(page, 'scenario=resident', 'dark', 'borealis-27b');
    await expect(cost(page).locator('[data-rate]')).toHaveText('€0.30 per 1M answer tokens');
    await expect(cost(page)).toContainText('GPU only · 62% measured · approximate');

    await open(page, 'scenario=resident', 'dark', 'gale-code-24b');
    await expect(cost(page)).toContainText('CPU and GPU · few answers so far');
  });

  test('a model that has not answered while measured has no figure, and says when one appears', async ({ page }) => {
    await open(page, 'scenario=resident', 'dark', 'cinder-27b-awq');

    await expect(cost(page)).toContainText('Not measured yet. The cost appears after the first answers.');
    await expect(cost(page).locator('[data-rate]')).toHaveCount(0);
    // there is no figure, so there is nothing to call an estimate
    await expect(cost(page).getByText('Estimate', { exact: true })).toHaveCount(0);
  });

  test('without a price it shows the energy of a million tokens, asks for a price and sets one from the card', async ({ page }) => {
    await open(page, 'scenario=resident&price=none');

    await expect(cost(page).locator('[data-rate]')).toHaveText(/^1\.31\s*kWh per 1M answer tokens$/);
    await expect(cost(page)).toContainText('Set an electricity price to see the cost.');
    // the rate is worked out from the answers that were measured, in kWh as in money: an estimate
    await expect(cost(page).getByText('Estimate', { exact: true })).toBeVisible();
    await cost(page).getByRole('button', { name: 'Set price' }).click();
    const dialog = page.getByRole('dialog', { name: 'Electricity price' });
    await dialog.getByRole('textbox', { name: 'Price' }).fill('0,5');
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);

    await expect(cost(page).locator('[data-rate]')).toHaveText('€0.66 per 1M answer tokens');
  });

  test('is clean in German and with no ledger at all', async ({ page }) => {
    await page.goto('/?scenario=resident&lang=de&theme=dark#/models/aster-35b-a3b');
    await ready(page);
    await expect(cost(page).locator('[data-rate]')).toHaveText(/^0,42\s*€ je 1M Antwort-Tokens$/);
    await expect(cost(page)).toContainText('CPU und GPU · 94 % gemessen');

    await open(page, 'scenario=resident&energy=off');
    await expect(cost(page)).toContainText('Not measured yet.');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });
});
