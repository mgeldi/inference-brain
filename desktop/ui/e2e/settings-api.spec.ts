import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// Task UI9: the "API" section of Settings — what a harness can use. The section names the
// OpenAI-compatible address and the key door of the public port, the control socket with the routes
// a tool on this PC needs, and the commands a person copies out of it. The page shows the live values
// of the scenario (`GET /gateway`, `paths.socket`, `catalog.settings`), and an example never holds a
// key: the fixture's own token is the canary that proves it. Screenshots for the review go to
// target/agent/shots/ui9-*.png (target/ is ignored by git).

const ADDRESS = 'http://127.0.0.1:8081/v1';
const SOCKET = '$XDG_RUNTIME_DIR/inference-brain/control.sock';
const MODEL = 'strata-swift-1-5-iq3-s';
const TOKEN = /ib_test_[0-9a-f]{32}/;
const PLACEHOLDER = '$IB_KEY';

const ROUTES = ['GET /status', 'POST /switch', 'POST /unload', 'POST /lease', 'POST /lease/release', 'GET /energy/history', 'GET /events'];

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

/** The side navigation of the Settings page, in the two languages, in page order. */
const NAV_LABEL = { en: 'Settings sections', de: 'Abschnitte der Einstellungen' } as const;
const NAMES = {
  en: ['General', 'Appearance', 'Connection', 'Sleep and memory', 'GPU lending', 'Energy', 'Credentials', 'API', 'Diagnostics'],
  de: ['Allgemein', 'Darstellung', 'Verbindung', 'Schlaf und Gedächtnis', 'GPU-Ausleihe', 'Energie', 'Zugangsdaten', 'API', 'Diagnose'],
} as const;

/** The window of the review: 1280 × 860, the shipped width the design asks a page to hold. */
const REVIEW = { width: 1280, height: 860 };

interface Fixture {
  productSnapshot(): Promise<{ catalog: { settings: Record<string, unknown> } }>;
  push(event: unknown): void;
}

/** Opens Settings in the fixture and waits for the API section to be drawn. */
async function open(page: Page, query: string, theme: 'dark' | 'light' = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  // The section's routes, socket and commands are Expert's: the tests read them there.
  await page.goto(`/?${query}${query.includes('mode=') ? '' : '&mode=expert'}&theme=${theme}#/settings`);
  await ready(page);
  await expect(page.locator('#api')).toBeVisible();
  await settled(page);
}

const row = (page: Page, id: string): Locator => page.locator(`[data-setting="${id}"]`);

/** The catalog settings of the running scenario, with `extra` written over them. */
function pushSettings(page: Page, extra: Record<string, unknown>): Promise<void> {
  return page.evaluate((values) => {
    const api = Reflect.get(window, 'ibFixture') as Fixture;
    return api.productSnapshot().then((snapshot) => {
      api.push({ kind: 'product', snapshot: { ...snapshot, catalog: { ...snapshot.catalog, settings: { ...snapshot.catalog.settings, ...values } } } });
    });
  }, extra);
}

/** The text of a code block of the section, line breaks as a person reads them. */
function block(page: Page, title: string): Locator {
  return row(page, 'api-examples').locator('div.grid.gap-1').filter({ hasText: title });
}

/** Writes a review screenshot of the section, and returns the path it took. */
async function shot(page: Page, name: string): Promise<string> {
  mkdirSync(SHOTS, { recursive: true });
  const path = resolve(SHOTS, `ui9-${name}.png`);
  await row(page, 'api-address').scrollIntoViewIfNeeded();
  await settled(page);
  await page.screenshot({ path });
  return path;
}

test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

test.describe('the section and its place', () => {
  for (const lang of ['en', 'de'] as const) {
    test(`sits before Diagnostics, and the side navigation names it (${lang})`, async ({ page }) => {
      await open(page, `scenario=ready&lang=${lang}&mode=simple`);
      const ids = await page.evaluate(() => [...document.querySelectorAll('#main section[id]')].map((section) => section.id));
      expect(ids.indexOf('api'), 'API comes after Credentials').toBe(ids.indexOf('credentials') + 1);
      expect(ids.indexOf('diagnostics'), 'Diagnostics stays the last section').toBe(ids.length - 1);

      const nav = page.getByRole('navigation', { name: NAV_LABEL[lang] });
      await expect(nav.getByRole('button')).toHaveText(NAMES[lang]);

      await nav.getByRole('button', { name: 'API', exact: true }).click();
      await expect(nav.getByRole('button', { name: 'API', exact: true })).toHaveAttribute('aria-current', 'location');
      await expect(row(page, 'api-address')).toBeInViewport();
    });
  }

  for (const lang of ['de', 'en'] as const) {
    test(`in the Simple view says what an app needs to connect, and nothing of the socket (WIN-257, ${lang})`, async ({ page }) => {
      await open(page, `scenario=ready&lang=${lang}&mode=simple`);
      const section = page.locator('#api');
      for (const id of ['api-address', 'api-models', 'api-chat', 'api-key', 'api-examples']) {
        await expect(row(page, id)).toBeVisible();
      }
      await expect(row(page, 'api-models')).toContainText('GET /v1/models');
      await expect(row(page, 'api-chat')).toContainText('POST /v1/chat/completions');
      await expect(row(page, 'api-examples').getByRole('button')).toHaveCount(2);
      await expect(row(page, 'api-examples')).toContainText(PLACEHOLDER);
      for (const id of ['api-routing', 'api-socket', 'api-routes', 'api-reference']) {
        await expect(row(page, id)).toHaveCount(0);
      }
      for (const word of ['gateway_routing', '409', 'Socket', 'Harness', 'GET /status']) {
        await expect(section).not.toContainText(word);
      }
      const overflow = await section.evaluate((el) => el.scrollWidth - el.clientWidth);
      expect(overflow, 'no sideways overflow').toBeLessThanOrEqual(0);
    });
  }

  test('shows the live address and the two request routes of the port', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await expect(row(page, 'api-address').getByTitle(ADDRESS)).toHaveText(ADDRESS);
    await expect(row(page, 'api-models')).toContainText('GET /v1/models');
    await expect(row(page, 'api-chat')).toContainText('POST /v1/chat/completions');
    await expect(row(page, 'api-models')).toContainText('stands first');

    await row(page, 'api-address').getByRole('button', { name: 'Copy base URL' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(ADDRESS);
  });

  test('says the catalog’s routing word, and follows a catalog that says another', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    // The fixture catalog states none, so the documented default stands.
    await expect(row(page, 'api-routing')).toContainText('route');
    await expect(row(page, 'api-routing').locator('li[data-current="true"]')).toContainText('route');
    await expect(row(page, 'api-routing')).toContainText('fixed');
    await expect(row(page, 'api-routing')).toContainText('loaded');

    await pushSettings(page, { gateway_routing: 'fixed' });
    await expect(row(page, 'api-routing')).toContainText('409');
    await expect(row(page, 'api-routing').locator('li[data-current="true"]')).toContainText('fixed');
  });

  test('names the live socket and the routes a harness on this PC needs', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await expect(row(page, 'api-socket').getByText(SOCKET)).toBeVisible();
    await row(page, 'api-socket').getByRole('button', { name: 'Copy socket path' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(SOCKET);

    for (const route of ROUTES) await expect(row(page, 'api-routes').getByText(route, { exact: true })).toBeVisible();
    // The bodies are the reference's, beside the route they belong to.
    await expect(row(page, 'api-routes')).toContainText('{"model": "…", "preset": "…", "port": 8081}');
    await expect(row(page, 'api-routes')).toContainText('{"lease_id": "…"}');
  });

  test('names the reference file and opens nothing: the shell has no command for it', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await expect(row(page, 'api-reference')).toContainText('docs/control-api.md');
    expect(await row(page, 'api-reference').getByRole('link').count()).toBe(0);
    expect(await row(page, 'api-reference').getByRole('button').count()).toBe(0);
    expect(await calls(page)).not.toContain('shell.openUrl');
  });
});

test.describe('the key and the examples', () => {
  test('the key stays behind the reveal door, and no example holds it', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const before = await page.evaluate(() => document.body.innerText);
    expect(before).not.toMatch(TOKEN);
    expect(before).toContain(PLACEHOLDER);

    // The same door the Connection section has, inside this section's own key row.
    const key = row(page, 'api-key').getByRole('group', { name: 'API key' });
    await key.getByRole('button', { name: 'Show key' }).click();
    await expect(key.getByText(TOKEN)).toBeVisible();
    expect(await calls(page)).toContain('token.reveal');
    await key.getByRole('button', { name: 'Copy key' }).click();
    expect(await calls(page)).toContain('token.copy');

    // The examples keep the placeholder while the key stands behind the door.
    await expect(row(page, 'api-examples')).not.toContainText(TOKEN);
    await key.getByRole('button', { name: 'Hide key' }).click();
    await expect(key.getByText(TOKEN)).toHaveCount(0);
  });

  test('a chat request against the live address, copied whole', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const chat = block(page, 'A chat request');
    const text = await chat.locator('span[title]').innerText();
    expect(text).toContain(`${ADDRESS}/chat/completions`);
    expect(text).toContain(`Bearer ${PLACEHOLDER}`);
    expect(text).toContain(MODEL);
    expect(text).not.toMatch(TOKEN);

    await chat.getByRole('button', { name: 'Copy' }).click();
    expect((await page.evaluate(() => navigator.clipboard.readText())).replaceAll('\r\n', '\n')).toBe(text);
  });

  test('the status call over the live socket, with no key in it', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const status = block(page, 'The status over the socket');
    const text = await status.locator('span[title]').innerText();
    expect(text).toContain('--unix-socket');
    expect(text).toContain(SOCKET);
    expect(text).toContain('http://localhost/status');
    expect(text).not.toContain('Bearer');

    await status.getByRole('button', { name: 'Copy' }).click();
    expect((await page.evaluate(() => navigator.clipboard.readText())).replaceAll('\r\n', '\n')).toBe(text);
  });

  test('the Python client is pointed at the live address', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    const python = block(page, 'A Python client');
    const text = await python.locator('span[title]').innerText();
    expect(text).toContain(`base_url="${ADDRESS}"`);
    expect(text).toContain(`api_key=os.environ["${PLACEHOLDER.slice(1)}"]`);
    expect(text).toContain(MODEL);
    expect(text).not.toMatch(TOKEN);
  });

  test('in German the section speaks German, and the placeholder stays', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de');
    await expect(row(page, 'api-examples')).toContainText('Eine Chat-Anfrage');
    await expect(row(page, 'api-examples')).toContainText(PLACEHOLDER);
    await expect(row(page, 'api-socket').getByRole('button', { name: 'Socket-Pfad kopieren' })).toBeVisible();
    await expect(row(page, 'api-routes')).toContainText('Die Routen, die ein Werkzeug auf diesem PC braucht');
    await expect(row(page, 'api-reference')).toContainText('docs/control-api.md');
  });
});

test.describe('the page holds', () => {
  test('in a narrow window: no horizontal overflow, no serious violation, no console trouble', async ({ page, baseURL }) => {
    for (const query of ['scenario=ready&lang=en', 'scenario=ready&lang=de', 'scenario=ready&lang=xx']) {
      const seen = await watch(page, baseURL ?? '');
      await page.setViewportSize({ width: 800, height: 520 });
      await open(page, query);
      await row(page, 'api-examples').scrollIntoViewIfNeeded();
      await settled(page);
      expect(await overflow(page), query).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page), query).toEqual([]);
      expect(seen.problems, query).toEqual([]);
      expect(seen.foreign, query).toEqual([]);
    }
  });

  test('nothing of the section is cut, scrolled away or off the page: measured at 1280 × 860', async ({ page }) => {
    for (const lang of ['en', 'de'] as const) {
      await page.setViewportSize(REVIEW);
      await open(page, `scenario=ready&lang=${lang}`);
      const audit = await page.evaluate(() => {
        const section = document.getElementById('api');
        if (section === null) throw new Error('no API section');
        const clip: string[] = [];
        const spread: string[] = [];
        const edge = section.getBoundingClientRect();
        const words = (node: HTMLElement): string => `${node.tagName.toLowerCase()}:${node.textContent.trim().slice(0, 26)}`;
        for (const node of [...section.querySelectorAll<HTMLElement>('*')]) {
          const style = getComputedStyle(node);
          const wider = node.scrollWidth > node.clientWidth + 1;
          const hides = style.overflowX === 'hidden' || style.overflowX === 'clip' || style.textOverflow === 'ellipsis';
          // Text a person cannot read: cut by a box that hides it, or pushed over a neighbour. A box of
          // less than two pixels is the screen-reader-only kind, which is not meant to be seen at all.
          if (wider && node.clientWidth > 2 && node.getAttribute('title') === null) clip.push(`${words(node)} (${String(node.scrollWidth)} > ${String(node.clientWidth)}, ${hides ? 'hidden' : 'visible'})`);
          const box = node.getBoundingClientRect();
          if (box.width > 0 && box.height > 0 && (box.right > edge.right + 1.5 || box.left < edge.left - 1.5)) spread.push(`${words(node)} at ${String(Math.round(box.left))}…${String(Math.round(box.right))}`);
        }
        // Every code block stands whole: no line hidden behind a scroll, and the copy button beside the text.
        const blocks: string[] = [];
        for (const node of [...section.querySelectorAll<HTMLElement>('span[title]')]) {
          const lines = node.textContent.split('\n').length;
          if (node.scrollWidth > node.clientWidth + 1 || node.scrollHeight > node.clientHeight + 1) blocks.push(`${String(lines)} lines do not fit`);
          const field = node.closest('div');
          const button = field === null ? null : field.querySelector<HTMLElement>('button');
          if (field === null || button === null) blocks.push('a block without its copy button');
          else {
            const text = node.getBoundingClientRect();
            const icon = button.getBoundingClientRect();
            if (icon.left < text.right - 0.5) blocks.push('the copy button stands over the text');
          }
        }
        return { clip, spread, blocks, lines: section.querySelectorAll('span[title]').length };
      });
      expect(audit.clip, lang).toEqual([]);
      expect(audit.spread, lang).toEqual([]);
      expect(audit.blocks, lang).toEqual([]);
      expect(audit.lines, lang).toBeGreaterThanOrEqual(4);
      expect(await overflow(page), lang).toBeLessThanOrEqual(0);
    }
  });

  test('in the shipped 1280 × 860 window: no overflow, no cut, a serious-free page', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await page.setViewportSize(REVIEW);
    await open(page, 'scenario=ready&lang=en');
    for (const id of ['api-address', 'api-key', 'api-routing', 'api-socket', 'api-routes', 'api-examples', 'api-reference']) {
      await row(page, id).scrollIntoViewIfNeeded();
      await settled(page);
      expect(await overflow(page), id).toBeLessThanOrEqual(0);
    }

    // A code block is read in full: the text a person copies is the text the block shows.
    const chat = await block(page, 'A chat request').locator('span[title]').innerText();
    expect(chat.split('\n').length).toBeGreaterThan(1);
    expect(chat).toContain(`${ADDRESS}/chat/completions`);
    const shown = await block(page, 'A chat request').locator('span[title]').textContent();
    expect(shown === null ? '' : shown.replace(/\s+\n/g, '\n')).toContain('curl -sS');

    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
});

test.describe('screenshots for the review (1280 × 860, dark)', () => {
  for (const lang of ['en', 'de'] as const) {
    test(`the API section (${lang})`, async ({ page }) => {
      await page.setViewportSize(REVIEW);
      await open(page, `scenario=ready&lang=${lang}`);
      await shot(page, `top-${lang}`);
      await row(page, 'api-routing').scrollIntoViewIfNeeded();
      await settled(page);
      await page.screenshot({ path: resolve(SHOTS, `ui9-middle-${lang}.png`) });
      await row(page, 'api-examples').scrollIntoViewIfNeeded();
      await settled(page);
      await page.screenshot({ path: resolve(SHOTS, `ui9-examples-${lang}.png`) });
    });
  }
});
