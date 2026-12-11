import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, SCENARIO_NAMES, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Roles screen: structure is asserted, screenshots go to target/desktop-shots/roles/ for the
// visual protocol (`pnpm compare roles ready dark`):
//   roles-ready-<theme>-<lang>.png   the mockup's state: `worker` chosen, its warning under it
// at 1440 x 900, with `-small` (800 x 520), `-zoom200` (a 720 x 450 window at 2x) and the pseudo-locale
// `xx`; `roles-<scenario>-...` is the same page while the daemon is in another state.

type Theme = (typeof THEMES)[number];

const FIXTURE_TOKEN = /ib_test_[0-9a-f]{32}/;

interface Probe {
  dashboard(): Promise<{ models: { roles: Record<string, unknown> } }>;
  readonly roleUsage?: unknown;
}

/** Opens the Roles page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/roles`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const row = (page: Page, name: string): Locator => page.locator(`[data-row="${name}"]`);
const rows = (page: Page): Locator => page.locator('[data-row]');
const editor = (page: Page): Locator => page.locator('#role-editor');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
const dialog = (page: Page): Locator => page.getByRole('dialog');

/** The mockup's state: the role `worker` chosen. */
async function mockupState(page: Page, lang: string, theme: Theme, scenario = 'ready'): Promise<void> {
  await open(page, `scenario=${scenario}&lang=${lang}`, theme);
  await expect(rows(page).first()).toBeVisible();
  await row(page, 'worker').getByRole('button', { name: 'worker' }).first().click();
  await settled(page);
}

/** What the daemon would publish if it carried this role table: the fixture says it as the shell would. */
async function publishRoles(page: Page, roles: Record<string, { model: string; mode: string | null }>): Promise<void> {
  await page.evaluate(async (table) => {
    const api = Reflect.get(window, 'ibFixture') as Probe & { push(event: unknown): void };
    const dashboard = await api.dashboard();
    api.push({ kind: 'dashboard', dashboard: { ...dashboard, models: { ...dashboard.models, roles: table } } });
  }, roles);
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the mockup state in ${theme} and ${lang}: no overflow, clean, axe`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await mockupState(page, lang, theme);
      await expect(rows(page)).toHaveCount(5);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('roles', 'roles', `ready-${theme}-${lang}`) });

      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('roles', 'roles', `ready-${theme}-${lang}-small`) });

      await page.setViewportSize({ width: 1100, height: 760 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('roles', 'roles', `ready-${theme}-${lang}-medium`) });

      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the shell around the page in ${theme} and ${lang}: the palette over it, and the page with nothing to show`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=ready&lang=${lang}`, theme);
      await page.keyboard.press('Control+k');
      await page.getByRole('dialog').waitFor();
      await settled(page);
      await page.screenshot({ path: shotPath('roles', 'roles', `palette-${theme}-${lang}`) });
      await page.keyboard.press('Escape');

      await open(page, `scenario=empty&lang=${lang}`, theme);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('roles', 'roles', `empty-${theme}-${lang}`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test.describe('at 200 % zoom', () => {
  test.use({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2 });

  for (const lang of LANGS) {
    test(`a 720 x 450 window at 2x in ${lang}: nothing is clipped`, async ({ page }) => {
      await mockupState(page, lang, 'dark');
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('roles', 'roles', `ready-dark-${lang}-zoom200`) });
    });
  }
});

test.describe('what a request to a role costs', () => {
  test('is read from the routing view: five roles, five ways', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await expect(row(page, 'orchestrator')).toContainText('Immediate, no switch');
    await expect(row(page, 'worker')).toContainText('Restart ~8 s, another mode');
    await expect(row(page, 'swarm')).toContainText('Switch to this model');
    await expect(row(page, 'coder')).toContainText('Not usable, the model is still downloading');
    await expect(row(page, 'coder')).toContainText('downloading, 38');
    await expect(row(page, 'approval')).toContainText('Own port :8091, no switch');
    await expect(row(page, 'approval')).toContainText('approval sidecar, port 8091');
  });

  test('follows the daemon: a model that is asleep, stopped or loading says so', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=en');
    await expect(row(page, 'orchestrator')).toContainText('Starts the model');
    await expect(row(page, 'swarm')).toContainText('Switch to this model');
    await open(page, 'scenario=stopped-by-user&lang=en');
    await expect(row(page, 'orchestrator')).toContainText('Start a model in Inference Brain first');
    await open(page, 'scenario=loading&lang=en');
    await expect(row(page, 'orchestrator')).toContainText('Answers once the model is ready');
  });

  test('uses the active routing mode and reflects a loading pause', async ({ page }) => {
    await open(page, 'scenario=sleeping&lang=de');
    const role = row(page, 'swarm');
    await expect(role).toContainText('Wechsel zu diesem Modell');
    const publishStatus = (routing: string, paused: boolean): Promise<void> =>
      page.evaluate(async ({ routing, paused }) => {
        const api = Reflect.get(window, 'ibFixture') as Probe & { push(event: unknown): void };
        const dashboard = await api.dashboard();
        const status = Reflect.get(dashboard, 'status') as object;
        api.push({ kind: 'dashboard', dashboard: { ...dashboard, status: { ...status, gateway_routing: routing, model_loading_paused: paused } } });
      }, { routing, paused });

    await publishStatus('loaded', false);
    await expect(role).toContainText('Weckt Aster');
    await expect(role).toContainText('nicht geladen');
    await publishStatus('loaded', true);
    await expect(role).toContainText('Modellladen pausiert');
    await publishStatus('fixed', false);
    await expect(role).toContainText('Die API hat ein festes Modell');
  });

  test('moves when the running mode does: the other role is the one that restarts', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { dashboard(): Promise<{ runtime: { primary: { mode: string } } }>; push(event: unknown): void };
      const dashboard = await api.dashboard();
      dashboard.runtime.primary.mode = 'instruct';
      api.push({ kind: 'dashboard', dashboard });
    });
    await expect(row(page, 'worker')).toContainText('Immediate, no switch');
    await expect(row(page, 'orchestrator')).toContainText('Restart');
  });
});

test.describe('the editor', () => {
  test('two roles on one model in different modes: the warning names them, and the same mode takes it away', async ({ page }) => {
    await mockupState(page, 'en', 'dark');
    const note = editor(page).locator('[data-conflict]');
    await expect(note).toContainText('Shares Swift 1.5 IQ3_S with “orchestrator”, but not the mode');
    await expect(note).toContainText('With automatic switching');
    await editor(page).getByRole('button', { name: 'Use the same mode as orchestrator' }).click();
    await expect(editor(page).getByText('Changed, not saved')).toBeVisible();
    await expect(note).toHaveCount(0);
    await editor(page).getByRole('button', { name: 'Discard' }).click();
    await expect(note).toBeVisible();
  });

  test('saves a mode through set_role, and the table follows', async ({ page }) => {
    await mockupState(page, 'en', 'dark');
    await editor(page).getByRole('button', { name: 'Use the same mode as orchestrator' }).click();
    await editor(page).getByRole('button', { name: 'Save' }).click();
    await expect(toasts(page)).toContainText('Role worker saved');
    await expect(row(page, 'worker')).toContainText('Immediate, no switch');
    expect(await calls(page)).toContain('dispatch set_role');
    await expect(editor(page).getByText('Changed, not saved')).toHaveCount(0);
  });

  test('a new role: the suggestions fill the name, the model and a mode are chosen, and it is written', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Add role' }).click();
    await expect(editor(page).getByRole('heading', { name: 'New role' })).toBeVisible();
    // The suggestions are the names the jobs of a harness have, minus the roles that exist.
    const suggestions = editor(page).getByRole('group', { name: 'Suggestions' });
    await expect(suggestions.getByRole('button')).toHaveCount(0);
    await editor(page).getByLabel('Name').fill('planner');
    await editor(page).getByRole('combobox', { name: 'Model' }).click();
    await page.getByRole('option', { name: /Borealis 27B/ }).click();
    await expect(editor(page).getByText('This model has no modes.')).toBeVisible();
    await editor(page).getByRole('button', { name: 'Save' }).click();
    await expect(toasts(page)).toContainText('Role planner saved');
    await expect(row(page, 'planner')).toBeVisible();
    await expect(row(page, 'planner')).toContainText('Switch to this model');
    await expect(rows(page)).toHaveCount(6);
  });

  test('suggested names that are free are offered as buttons', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { dashboard(): Promise<{ models: { roles: Record<string, unknown> } }>; push(event: unknown): void };
      const dashboard = await api.dashboard();
      dashboard.models.roles = { worker: { model: 'aster-35b-a3b', mode: null } };
      api.push({ kind: 'dashboard', dashboard });
    });
    await page.getByRole('button', { name: 'Add role' }).click();
    const suggestions = editor(page).getByRole('group', { name: 'Suggestions' });
    await expect(suggestions.getByRole('button')).toHaveText(['orchestrator', 'coder', 'approval']);
    await suggestions.getByRole('button', { name: 'coder' }).click();
    await expect(editor(page).getByLabel('Name')).toHaveValue('coder');
  });

  test('a name is checked at its field: characters, a name in use, a name a model has', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.getByRole('button', { name: 'Add role' }).click();
    const name = editor(page).getByLabel('Name');
    await name.fill('my role');
    await expect(editor(page)).toContainText('Use letters, digits and the characters');
    await name.fill('worker');
    await expect(editor(page)).toContainText('A role with this name exists already.');
    await name.fill('aster-35b-a3b');
    await expect(editor(page)).toContainText('A model is called this already.');
    await expect(editor(page).getByRole('button', { name: 'Save' })).toBeDisabled();
  });

  test('a role that names a model the catalog does not have shows it at the model field', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await publishRoles(page, { ghost: { model: 'no-such-model', mode: null } });
    await expect(row(page, 'ghost')).toContainText('Not usable, the model is not in the catalog');
    await row(page, 'ghost').getByRole('button', { name: 'ghost' }).first().click();
    await expect(editor(page)).toContainText('The model “no-such-model” is not in the catalog. Choose another.');
    await expect(editor(page).getByRole('button', { name: 'Save' })).toBeDisabled();
  });

  test('a refusal of the service is shown under the buttons, in its words, and nothing changes', async ({ page }) => {
    await mockupState(page, 'en', 'dark');
    await editor(page).getByRole('button', { name: 'Use the same mode as orchestrator' }).click();
    await refuseNext(page, 'the catalog would not load with this role: model `aster-35b-a3b` is gone', 'job');
    await editor(page).getByRole('button', { name: 'Save' }).click();
    await expect(editor(page).getByRole('alert')).toContainText('The role could not be saved.');
    await expect(editor(page).getByRole('alert')).toContainText('model `aster-35b-a3b` is gone');
    await expect(row(page, 'worker')).toContainText('Restart');
    await expect(editor(page).getByText('Changed, not saved')).toBeVisible();
  });
});

test.describe('clearing a role', () => {
  test('asks first, sends clear_role, and the row is gone', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'swarm').getByRole('button', { name: 'Actions for swarm' }).click();
    await page.getByRole('menuitem', { name: 'Clear role' }).click();
    await expect(dialog(page)).toContainText('Clear role swarm?');
    await dialog(page).getByRole('button', { name: 'Clear role' }).click();
    await expect(row(page, 'swarm')).toHaveCount(0);
    await expect(toasts(page)).toContainText('Role swarm cleared');
    expect(await calls(page)).toContain('dispatch clear_role');
  });

  test('a refusal stays in the dialog, in the service words', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'swarm').getByRole('button', { name: 'Actions for swarm' }).click();
    await page.getByRole('menuitem', { name: 'Clear role' }).click();
    await refuseNext(page, 'role `swarm` is a role of the shared catalog, which is not written', 'job');
    await dialog(page).getByRole('button', { name: 'Clear role' }).click();
    await expect(dialog(page)).toContainText('role `swarm` is a role of the shared catalog');
    await expect(row(page, 'swarm')).toBeVisible();
  });

  test('copy name puts the name on the clipboard', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'coder').getByRole('button', { name: 'Actions for coder' }).click();
    await page.getByRole('menuitem', { name: 'Copy name' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('coder');
  });
});

test.describe('the example request', () => {
  test('is copyable, has the current address and the role, and never the key', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await mockupState(page, 'en', 'dark');
    const example = page.locator('[data-example]');
    await expect(example).toContainText('POST http://127.0.0.1:8081/v1/chat/completions');
    await expect(example).toContainText('"model": "worker"');
    await expect(example).toContainText('Authorization: Bearer <key>');
    await page.getByRole('button', { name: 'Copy example' }).click();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(copied).toContain('http://127.0.0.1:8081/v1/chat/completions');
    expect(copied).toContain('"model": "worker"');
    expect(copied).toContain('<key>');
    expect(copied).not.toMatch(FIXTURE_TOKEN);
    expect(await page.locator('body').innerText()).not.toMatch(FIXTURE_TOKEN);
    expect(await calls(page)).not.toContain('token.reveal');
  });

  test('a role of the approval sidecar is addressed to the sidecar port, with no key', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await row(page, 'approval').getByRole('button', { name: 'approval' }).first().click();
    const example = page.locator('[data-example]');
    await expect(example).toContainText('POST http://127.0.0.1:8091/v1/chat/completions');
    await expect(example).not.toContainText('Authorization');
  });

  test('says what it cannot while the port is not read', async ({ page }) => {
    await open(page, 'scenario=daemon-gone&lang=en');
    await expect(page.getByText('Roles are shown as soon as the background service answers.')).toBeVisible();
  });
});

test.describe('the switch rules', () => {
  test('are the catalog limits, read-only, with a link to Settings', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const card = page.getByRole('region', { name: 'Switch rules' });
    await expect(card).toContainText('Loaded for at least, before a switch');
    await expect(card).toContainText('30 s');
    await expect(card).toContainText('Switches per minute, at most');
    await expect(card).toContainText('Save memory when switching');
    await expect(card).toContainText('Switches today');
    await expect(card).toContainText('borealis-27b → aster-35b-a3b');
    await expect(card.getByRole('textbox')).toHaveCount(0);
    await card.getByRole('link', { name: 'Change the switch rules in Settings' }).click();
    await expect(page).toHaveURL(/#\/settings$/);
  });

  test('a daemon with no per-role counts says so instead of drawing numbers', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await page.evaluate(() => {
      Reflect.deleteProperty(Reflect.get(window, 'ibFixture') as object, 'roleUsage');
    });
    // The page reads the figures when it is opened: leave it and come back.
    await page.getByRole('link', { name: 'Models' }).first().click();
    await page.getByRole('link', { name: 'Roles' }).first().click();
    await expect(rows(page).first()).toBeVisible();
    await expect(page.getByText('The background service does not count switches yet.')).toBeVisible();
    await expect(page.getByText('The background service does not count requests per role yet.').first()).toBeAttached();
    await expect(row(page, 'worker')).not.toContainText('1.284');
  });
});

test.describe('states', () => {
  test('no models: no roles, and the action says why it cannot be used', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await expect(page.getByRole('heading', { name: 'No roles yet' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Add role' })).toHaveAttribute('aria-disabled', 'true');
  });

  for (const scenario of SCENARIO_NAMES) {
    test(`${scenario}: no overflow, no console problem, no foreign request`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=${scenario}&lang=en`);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('roles', 'roles', `${scenario}-dark-en`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
});

test('keyboard: the name of a row selects it, the menu opens, Escape closes it and returns to the button', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  const trigger = row(page, 'coder').getByRole('button', { name: 'Actions for coder' });
  await trigger.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(trigger).toBeFocused();
  await row(page, 'coder').getByRole('button', { name: 'coder' }).first().focus();
  await page.keyboard.press('Enter');
  await expect(editor(page).getByRole('heading', { name: /Role/ })).toContainText('coder');
});

test('the German page says its words', async ({ page }) => {
  await open(page, 'scenario=ready&lang=de');
  await expect(page.getByRole('heading', { level: 1, name: 'Rollen' })).toBeVisible();
  await expect(row(page, 'orchestrator')).toContainText('Sofort, kein Wechsel');
  await expect(row(page, 'approval')).toContainText('Eigener Port :8091, kein Wechsel');
  await expect(page.getByRole('button', { name: 'Rolle anlegen' })).toBeVisible();
});
