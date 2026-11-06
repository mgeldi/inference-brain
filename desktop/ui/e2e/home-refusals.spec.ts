import { expect, test, type Page } from '@playwright/test';

import { overflow, push, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The start page where the app's own Test — sent by the strip of the running model (Task FT3) — is
// turned away by its gateway, where the Recent list words that refusal, and where the catalog holds
// a model that is not loaded. Structure is asserted; the pictures go to target/desktop-shots/ob2a/.

type Lang = 'en' | 'de';

/** Opens the start page of `scenario`. */
async function open(page: Page, scenario: string, lang: Lang = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=${scenario}&theme=dark&lang=${lang}#/`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

interface Probe {
  dashboard(): Promise<{ status: Record<string, unknown> & { transition: Record<string, unknown> | null; hibernation: Record<string, unknown> }; events: { events: unknown[] } | null } & Record<string, unknown>>;
}

/** The dashboard the fixture plays now, changed by `change` and handed to the window as the daemon's own. */
async function pushDashboard(page: Page, change: (dashboard: Awaited<ReturnType<Probe['dashboard']>>) => Awaited<ReturnType<Probe['dashboard']>>): Promise<void> {
  const dashboard = await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Probe).dashboard());
  await push(page, { kind: 'dashboard', dashboard: change(dashboard) });
}

const strip = (page: Page) => page.getByRole('region', { name: /^(Running model|Laufendes Modell)$/ });
const recent = (page: Page) => page.getByRole('region', { name: /^(Recent|Zuletzt)$/ });

/** The words the service sends with the refusal of the port, as the daemon writes the body (never shown). */
const RAW_BODY = '{"message":"this port demands a bearer token; the request presented none it accepts","type":"inference_gateway","code":"not_authorised"}';

test.describe('the test the gateway turned away', () => {
  test('says in plain words that the background service did not accept the key, never the raw body', async ({ page }) => {
    await open(page, 'ready');
    await refuseNext(page, 'The background service did not accept the key of this test. Restarting the background service fixes it.', 'job', undefined, { error_code: 'not_authorised' });

    await strip(page).getByRole('button', { name: 'Test' }).click();

    const words = strip(page).getByText('The background service did not accept the key of this test. Restarting the background service fixes it.');
    await expect(words).toBeVisible();
    await expect(strip(page).getByText(/inference_gateway|not_authorised|bearer/)).toHaveCount(0);
    expect(await page.content()).not.toContain(RAW_BODY);
    await settled(page);
    await page.screenshot({ path: shotPath('ob2a', 'home-test-refused', 'dark-en') });
  });

  test('says it in German', async ({ page }) => {
    await open(page, 'ready', 'de');
    await refuseNext(page, 'The background service did not accept the key of this test. Restarting the background service fixes it.', 'job', undefined, { error_code: 'not_authorised' });

    await strip(page).getByRole('button', { name: 'Testen' }).click();

    await expect(strip(page).getByText('Der Hintergrunddienst hat den Schlüssel dieses Tests nicht angenommen. Ein Neustart des Hintergrunddienstes behebt das.')).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('ob2a', 'home-test-refused', 'dark-de') });
  });

  test('keeps the service\'s own sentence for a refusal it has no words of its own for', async ({ page }) => {
    await open(page, 'ready');
    await refuseNext(page, 'The port is switching models; ask again in half a minute.', 'job', undefined, { error_code: 'model_switching' });

    await strip(page).getByRole('button', { name: 'Test' }).click();

    await expect(strip(page).getByText('The port is switching models; ask again in half a minute.')).toBeVisible();
  });
});

test.describe('the recent list on what the gateway and the power profile did', () => {
  test('words a client turned away at the door and a model that started without its power profile', async ({ page }) => {
    await open(page, 'ready');
    await pushDashboard(page, (dashboard) => {
      const now = Number(dashboard.sampled_at_ms ?? 0);
      const event = (id: number, ago: number, kind: string, severity: string, message: string) => ({ id, timestamp_ms: now - ago, kind, severity, message, pid: null, duration_ms: null, model: null });
      return {
        ...dashboard,
        events: {
          events: [
            event(901, 1000, 'gateway_auth_rejected', 'warn', 'refused a request from 127.0.0.1 to public inference port 8081: no valid bearer token (gateway_auth = token, R-8)'),
            event(902, 5000, 'host_performance_lost', 'warn', 'D-Bus handshake failed: EXTERNAL rejected by the server'),
          ],
        },
      };
    });

    const card = recent(page);
    await expect(card.getByRole('listitem').first()).toContainText('An app was turned away: it sent no valid key');
    await expect(card.getByRole('listitem').nth(1)).toContainText('The PC is not on its performance power profile');
    await expect(card.getByText(/R-8|gateway_auth|bearer|D-Bus|EXTERNAL/)).toHaveCount(0);
    await settled(page);
    await page.screenshot({ path: shotPath('ob2a', 'home-recent-refusals', 'dark-en') });
  });
});

test.describe('a catalog with a model that is not loaded', () => {
  /** A fresh daemon: up, nothing loaded, remembered or asked for, and not stopped by the owner. */
  async function freshDaemon(page: Page): Promise<void> {
    await pushDashboard(page, (dashboard) => ({
      ...dashboard,
      status: {
        ...dashboard.status,
        last_event: 'initialized',
        recovery: null,
        transition: dashboard.status.transition === null ? null : { ...dashboard.status.transition, requested_model: null, active_model: null },
      },
    }));
  }

  test('names the default model as not loaded and offers Start, never "No model yet"', async ({ page }) => {
    await open(page, 'stopped-by-user');
    await freshDaemon(page);

    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Aster 35B-A3B');
    await expect(page.getByRole('main').getByText('Not loaded')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Start model' })).toBeVisible();
    await expect(page.getByText('No model yet')).toHaveCount(0);
    await settled(page);
    await page.screenshot({ path: shotPath('ob2a', 'home-not-loaded', 'dark-en') });
  });

  test('says it in German', async ({ page }) => {
    await open(page, 'stopped-by-user', 'de');
    await freshDaemon(page);

    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Aster 35B-A3B');
    await expect(page.getByRole('main').getByText('Nicht geladen')).toBeVisible();
    await expect(page.getByText('Noch kein Modell')).toHaveCount(0);
    await page.screenshot({ path: shotPath('ob2a', 'home-not-loaded', 'dark-de') });
  });

  test('fits the window and is clean', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'stopped-by-user');
    await freshDaemon(page);

    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
  });
});
