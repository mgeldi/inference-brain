import { expect, test, type Page } from '@playwright/test';

import { calls, overflow, playScenario, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The start page against the fixture build. The structure is asserted (what each state says and
// offers, the token door, the quick test, the refusals); the pictures go to target/desktop-shots/home/
// (`home-<scenario>-<theme>-<lang>.png`) for the visual protocol (`pnpm compare home ready dark`).

/** The canary the fixture API reveals; it must never be in the page unless it is shown on request. */
const CANARY = 'ib_test_0123456789abcdef0123456789abcdef';

type Theme = 'dark' | 'light';
type Lang = 'en' | 'de' | 'xx';

test.use({ permissions: ['clipboard-read', 'clipboard-write'] });

/** Opens the start page of `scenario`; the address names the screen, so a bare setup does not redirect. */
async function open(page: Page, scenario: string, theme: Theme = 'dark', lang: Lang = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?scenario=${scenario}&theme=${theme}&lang=${lang}#/`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const head = (page: Page) => page.getByRole('heading', { level: 1 });
/** The strip of the running model: the row that replaced the page head and took the quick test. */
const strip = (page: Page) => page.getByRole('region', { name: /^(Running model|Laufendes Modell)$/ });
const connect = (page: Page) => page.getByRole('region', { name: /^(Connect|Verbinden)$/ });
const speed = (page: Page) => page.getByRole('region', { name: /^(Answer speed|Antworttempo)/ });
const lease = (page: Page) => page.getByRole('region', { name: /^(GPU lease|Ausleihe der Grafikkarte)$/ });
/** The words of a failed action under the head (the page's live regions are alerts too, and empty). */
const failure = (page: Page) => page.getByRole('alert').filter({ hasText: /\S/ });
const button = (page: Page, name: string | RegExp) => page.getByRole('button', { name });

test.describe('the connect card', () => {
  test('connect_card_shows_address_model_and_masked_key', async ({ page }) => {
    await open(page, 'ready');
    const card = connect(page);

    await expect(card.getByText('http://127.0.0.1:8081/v1')).toBeVisible();
    await expect(card.getByText('strata-swift-1-5-iq3-s')).toBeVisible();
    await expect(card.getByText('••••••••••••••••••••••••')).toBeVisible();
    await expect(card.getByText(CANARY)).toHaveCount(0);
    await expect(card.getByText('OpenAI-compatible')).toBeVisible();
  });

  test('eye_reveals_for_30s_then_masks_again', async ({ page }) => {
    await page.clock.install();
    await open(page, 'ready');
    const card = connect(page);

    await card.getByRole('button', { name: 'Show key' }).click();
    await expect(card.getByText(CANARY)).toBeVisible();
    await expect(card.getByRole('button', { name: 'Hide key' })).toHaveAttribute('aria-pressed', 'true');
    await page.clock.fastForward(29_000);
    await expect(card.getByText(CANARY)).toBeVisible();
    await page.clock.fastForward(2_000);
    await expect(card.getByText(CANARY)).toHaveCount(0);
    await expect(card.getByText('••••••••••••••••••••••••')).toBeVisible();
  });

  test('copy_key_uses_token_copy_and_never_puts_the_value_in_the_dom', async ({ page }) => {
    const messages: string[] = [];
    page.on('console', (message) => messages.push(message.text()));
    await open(page, 'ready');

    await connect(page).getByRole('button', { name: 'Copy key' }).click();
    await expect(connect(page).getByText('Copied')).toBeVisible();

    expect(await calls(page)).toContain('token.copy');
    expect(await calls(page)).not.toContain('token.reveal');
    expect(await page.content()).not.toContain(CANARY);
    expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(CANARY);
    expect(await page.evaluate(() => navigator.clipboard.readText())).not.toBe(CANARY);
    expect(messages.join('\n')).not.toContain(CANARY);
  });

  test('copies the address and the model name through the system clipboard', async ({ page }) => {
    await open(page, 'ready');

    await connect(page).getByRole('button', { name: 'Copy address' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('http://127.0.0.1:8081/v1');
    await connect(page).getByRole('button', { name: 'Copy model name' }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe('strata-swift-1-5-iq3-s');
    expect(await calls(page)).not.toContain('token.copy');
  });
});

test.describe('the quick test', () => {
  test('quick_test_posts_the_sample_and_shows_reply_and_timing', async ({ page }) => {
    await open(page, 'ready');
    const card = strip(page);

    await card.getByRole('button', { name: 'Test' }).click();
    await expect(card.getByText('Waiting for the answer')).toBeVisible();
    await expect(card.getByText('“The local connection is up and answering.”')).toBeVisible();
    await expect(card.getByText(/^0\.\d\d\ss$/)).toBeVisible();
    expect(await calls(page)).toContain('dispatch sample_inference');
  });

  test('says in German what the model answered in German, with a decimal comma', async ({ page }) => {
    await open(page, 'ready', 'dark', 'de');
    const card = strip(page);

    await card.getByRole('button', { name: 'Testen' }).click();
    await expect(card.getByText('„Die lokale Verbindung steht und antwortet.“')).toBeVisible();
    await expect(card.getByText(/^0,\d\d\ss$/)).toBeVisible();
  });

  test('says the speed is not reported when the engine reports none', async ({ page }) => {
    await open(page, 'notel');

    await strip(page).getByRole('button', { name: 'Test' }).click();
    await expect(strip(page).getByText(/^0\.\d\d\ss · speed not reported$/)).toBeVisible();
  });

  test('shows why a test did not go through, in the words it got', async ({ page }) => {
    await open(page, 'ready');
    await refuseNext(page, 'The model is not ready yet.', 'job');

    await strip(page).getByRole('button', { name: 'Test' }).click();
    await expect(strip(page).getByText('The model is not ready yet.')).toBeVisible();
  });

  test('is offered only while the model can answer', async ({ page }) => {
    for (const scenario of ['loading', 'sleeping', 'lease', 'failed', 'stopped-by-user', 'empty']) {
      await open(page, scenario);
      // The strip shows no test at all while the model cannot answer, and the Connect card has none.
      await expect(page.getByLabel('Test message'), scenario).toHaveCount(0);
      await expect(page.getByRole('button', { name: /^(Test|Testen)$/ }), scenario).toHaveCount(0);
    }
  });
});

test.describe('the speed card', () => {
  test('shows the hero figure, the average and the chart of the last five minutes, and offers the hour', async ({ page }) => {
    await open(page, 'ready');
    const card = speed(page);

    await expect(card.getByText('tokens per second')).toBeVisible();
    await expect(card.getByText('Average')).toBeVisible();
    await expect(card.getByText('Peak')).toBeVisible();
    // AA6: the hero and the read-out are the engine's per-request speed, token-weighted, with the
    // context depth it was measured at — not the newest 5-second sample.
    await expect(card.getByRole('img', { name: /Answer speed, last 5\s?min: average 128, peak 128 tokens per second at ~2\.9K context/ })).toBeVisible();
    await expect(card.getByText('5 min ago')).toBeVisible();

    await card.getByRole('radio', { name: '1 h' }).click();
    await expect(card.getByRole('img', { name: /Answer speed, last 1\s?h/ })).toBeVisible();
    await expect(card.getByText('1 h ago')).toBeVisible();
  });

  test('notel_state_names_the_reason_and_shows_gateway_counts', async ({ page }) => {
    await open(page, 'notel');
    const card = speed(page);

    await expect(card.getByText('This engine reports no speed')).toBeVisible();
    await expect(card.getByText(/does not read this engine's request figures/)).toBeVisible();
    await expect(card.getByText('Counted at the gateway', { exact: true })).toBeVisible();
    const counts = card.getByRole('definition');
    await expect(counts).toHaveText(['2', '0', '2', '7', '0']);
    await expect(card.getByText('In progress')).toBeVisible();
    await expect(card.getByText('Requests · 1 h')).toBeVisible();
    // Never a bare "no requests".
    await expect(page.getByText(/^no requests/i)).toHaveCount(0);
    await card.getByRole('link', { name: /Why\? Engine details/ }).click();
    expect(await page.evaluate(() => window.location.hash)).toBe('#/engines');
  });

  test('says the reason of an engine without speed in German, never in the daemon\'s English', async ({ page }) => {
    await open(page, 'notel', 'dark', 'de');
    const card = speed(page);

    await expect(card.getByText('Diese Engine meldet kein Tempo')).toBeVisible();
    await expect(card.getByText(/Inference Brain liest die Anfragezahlen dieser Engine noch nicht/)).toBeVisible();
    expect(await page.content()).not.toContain("does not read this engine's request figures");
  });

  test('paused states keep the frame and say why there is no measurement', async ({ page }) => {
    for (const [scenario, sentence] of [
      ['lease', 'Paused while the GPU is lent'],
      ['sleeping', 'Paused while the model sleeps'],
      ['stopped-by-user', 'Paused while no model runs'],
      ['loading', 'Appears once the model answers requests'],
    ] as const) {
      await open(page, scenario);
      await expect(speed(page).getByText(sentence), scenario).toBeVisible();
    }
  });
});

test.describe('the states', () => {
  test('lease_state_dims_connect_values_and_names_the_holder', async ({ page }) => {
    await open(page, 'lease');
    const card = connect(page);

    await expect(page.getByRole('main').getByText('GPU lent')).toHaveCount(2);
    await expect(head(page)).toHaveText('Aster 35B-A3B');
    // The sidebar's strip names the holder; anchored, because the meter's sentence for assistive
    // technology ("8.0 GB lent to render-job", SB1) names the holder too.
    await expect(page.getByText(/^GPU lent · to render-job/)).toBeVisible();
    await expect(card.getByText('http://127.0.0.1:8081/v1')).toHaveClass(/text-fg-3/);
    await expect(card.getByText('aster-35b-a3b')).toHaveClass(/text-fg-3/);
    await expect(card.getByText('••••••••••••••••••••••••')).not.toHaveClass(/text-fg-3/);
    await expect(card.getByText(/Answers again as soon as the GPU is back/)).toBeVisible();
    await expect(lease(page).getByText('Active')).toBeVisible();
    await expect(lease(page).getByText('render-job')).toBeVisible();
    await expect(lease(page).getByText('PID 5000')).toBeVisible();
    await expect(lease(page).getByText(/Asked for the GPU at \d\d:\d\d · synthetic render/)).toBeVisible();
  });

  test('take_gpu_back_asks_for_confirmation', async ({ page }) => {
    await open(page, 'lease');

    await button(page, 'Take GPU back').click();
    const dialog = page.getByRole('dialog', { name: 'Take the GPU back from render-job?' });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText(/loses the GPU immediately/)).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Cancel' })).toBeFocused();
    expect(await calls(page)).not.toContain('lease.revoke');

    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog).toBeHidden();
    expect(await calls(page)).not.toContain('lease.revoke');
    await expect(button(page, 'Take GPU back')).toBeFocused();

    await button(page, 'Take GPU back').click();
    await page.getByRole('dialog').getByRole('button', { name: 'Take GPU back' }).click();
    await expect.poll(() => calls(page)).toContain('lease.revoke');
    // The lease ends: the model loads again and the card says it has the GPU back.
    await expect(page.getByText('Loading').first()).toBeVisible();
    await expect(lease(page).getByText('No active lease')).toBeVisible();
  });

  test('a_refused_take_back_shows_its_words', async ({ page }) => {
    await open(page, 'lease');
    await refuseNext(page, 'The lease could not be ended: the daemon is busy (503).');

    await button(page, 'Take GPU back').click();
    await page.getByRole('dialog').getByRole('button', { name: 'Take GPU back' }).click();
    await expect(failure(page)).toHaveText(/The lease could not be ended: the daemon is busy \(503\)\./);
    await expect(lease(page).getByText('Active')).toBeVisible();
    await page.getByRole('button', { name: 'Dismiss' }).click();
    await expect(failure(page)).toHaveCount(0);
  });

  test('a_refused_switch_shows_its_words', async ({ page }) => {
    await open(page, 'stopped-by-user');
    await refuseNext(page, 'The daemon answered 409: a switch is already running.');

    await button(page, 'Start model').click();
    await expect(failure(page)).toHaveText(/The daemon answered 409: a switch is already running\./);
    await expect(head(page)).toHaveText('Aster 35B-A3B');
    await expect(page.getByText('Stopped').first()).toBeVisible();

    // The next try goes through; the job that failed says its own words.
    await page.getByRole('button', { name: 'Dismiss' }).click();
    await refuseNext(page, 'The daemon answered 503: the GPU is lent.', 'job');
    await button(page, 'Start model').click();
    await expect(failure(page)).toHaveText(/The daemon answered 503: the GPU is lent\./);
  });

  test('stopped_by_user_starts_the_model_again', async ({ page }) => {
    await open(page, 'stopped-by-user');
    await expect(page.getByRole('main').getByText('on purpose')).toBeVisible();

    await button(page, 'Start model').click();
    await expect(page.getByText('Loading').first()).toBeVisible();
    await expect(page.getByText('Ready').first()).toBeVisible();
    await expect(strip(page).getByRole('button', { name: 'Test' })).toBeVisible();
  });

  test('sleeping_wakes_with_the_primary_action', async ({ page }) => {
    await open(page, 'sleeping');
    await expect(page.getByText('Sleeping').first()).toBeVisible();
    await expect(connect(page).getByText(/The first request wakes it/)).toBeVisible();

    await button(page, 'Wake model').click();
    await expect(page.getByText('Ready').first()).toBeVisible();
  });

  test('failed_says_why_and_offers_to_try_again', async ({ page }) => {
    await open(page, 'failed');

    await expect(page.getByText('stopped unexpectedly').first()).toBeVisible();
    await expect(page.getByText(/Details are in the logs/)).toBeVisible();
    await expect(button(page, 'Try again')).toBeVisible();
    await button(page, 'Open logs').click();
    expect(await calls(page)).toContain('shell.openLogs');
  });

  test('empty_state_leads_to_the_wizard', async ({ page }) => {
    await open(page, 'empty');

    await expect(head(page)).toHaveText('No model yet');
    await expect(page.getByText('Not set up yet').first()).toBeVisible();
    await expect(connect(page).getByText('appears as soon as a model is loaded')).toBeVisible();
    // The one action comes before the Connect card.
    const above = await page.getByRole('button', { name: 'Start setup' }).boundingBox();
    const below = await connect(page).boundingBox();
    expect(above?.y ?? 0).toBeLessThan(below?.y ?? 0);
    await expect(page.getByText('Nothing has happened yet.')).toBeVisible();
    await page.getByRole('button', { name: 'Start setup' }).click();
    expect(await page.evaluate(() => window.location.hash)).toBe('#/wizard');
  });

  test('daemon_gone_scenario_shows_the_banner_and_recovery_action', async ({ page }) => {
    await open(page, 'daemon-gone');

    await expect(head(page)).toHaveText('Background service');
    await expect(page.getByText('Not answering').first()).toBeVisible();
    await expect(page.getByText('Nothing to show right now')).toBeVisible();
    await expect(page.getByRole('region', { name: /The background service \(daemon\) is not answering/ })).toBeVisible();

    await button(page, 'Start again').click();
    await expect.poll(() => calls(page)).toContain('daemon.start');
    // The daemon is back with no model loaded: the page offers the model it can start.
    await expect(button(page, 'Start model')).toBeVisible();
    await expect(page.getByText('Nothing to show right now')).toHaveCount(0);
  });

  test('says in words why the daemon could not be started again', async ({ page }) => {
    await open(page, 'daemon-gone');
    await refuseNext(page, 'this window was opened to attach only: it never starts a daemon');

    await button(page, 'Start again').click();
    await expect(failure(page).filter({ hasText: 'attach only' })).toBeVisible();
    await expect(button(page, 'Start again')).toBeEnabled();
  });

  test('says the service was stopped on purpose when the shell said so', async ({ page }) => {
    await open(page, 'daemon-gone');
    await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as { push(event: unknown): void };
      api.push({ kind: 'notice', notice: { kind: 'daemon_stopped_by_user' } });
    });

    await expect(page.getByText('The background service is stopped')).toBeVisible();
    await expect(page.getByText('Stopped', { exact: true }).first()).toBeVisible();
  });

  test('follows the daemon while the page is open', async ({ page }) => {
    await open(page, 'ready');
    await expect(head(page)).toHaveText('Swift 1.5 IQ3_S');

    await playScenario(page, 'lease');
    await expect(button(page, 'Take GPU back')).toBeVisible();
    await expect(button(page, 'Switch model')).toHaveCount(0);
    await playScenario(page, 'notel');
    await expect(head(page)).toHaveText('Cinder 27B');
    await expect(page.getByText('This engine reports no speed')).toBeVisible();
  });

  test('offers_no_manual_sleep_in_any_state', async ({ page }) => {
    for (const scenario of ['ready', 'notel', 'lease', 'sleeping', 'failed', 'stopped-by-user', 'empty', 'daemon-gone']) {
      await open(page, scenario);
      await expect(page.getByRole('button', { name: /sleep|schlaf/i }), scenario).toHaveCount(0);
    }
    await open(page, 'ready');
    await button(page, 'More actions').click();
    await expect(page.getByRole('menuitem')).toHaveText(['Switch model', 'Restart model', 'Switch to the fallback model (Gale Code 24B)', 'Open logs']);
    await expect(page.getByRole('menuitem', { name: /sleep/i })).toHaveCount(0);
  });

  test("restarts the model from the more-actions menu and stops it with the strip's button", async ({ page }) => {
    await open(page, 'ready');

    await button(page, 'More actions').click();
    await page.getByRole('menuitem', { name: 'Restart model' }).click();
    await expect.poll(() => calls(page)).toContain('dispatch control');
    await button(page, 'Stop').click();
    await expect(page.getByRole('main').getByText('on purpose')).toBeVisible();
  });
});

test.describe('the memory card and the recent events', () => {
  test('shows the GPU split into the model and the rest, the installed memory and the context', async ({ page }) => {
    await open(page, 'ready');
    const card = page.getByRole('region', { name: 'Memory' });

    await expect(card.getByRole('img', { name: '17.0 of 32.0 GB of GPU memory in use' })).toBeVisible();
    // UI7 (F7): the same model is the "Model" segment of both bars, its holding of the card and its
    // resident part of system memory. The system bar carries the installed size as its capacity, so
    // the line that used to read "92 GB installed" is gone.
    await expect(card.getByText('Model', { exact: true })).toHaveCount(2);
    // The other apps hold part of the card and part of system memory: both bars say so (rc13).
    await expect(card.getByText('Other apps')).toHaveCount(2);
    // The machine's memory in use (57.1 GB, the sidebar meter's figure), not the model's 2.0 GB alone.
    await expect(card.getByRole('img', { name: '57.1 of 93.6 GB of system memory in use' })).toBeVisible();
    await expect(card.getByText('92 GB installed')).toHaveCount(0);
    await expect(card.getByText('Memory in use')).toBeVisible();
    await expect(card.getByText('/ 32K tokens')).toBeVisible();
  });

  test('says the context is not reported when the engine reports none, in the Expert mode only', async ({ page }) => {
    // WIN-296: the Simple mode has no row that only says nothing was reported.
    await open(page, 'notel');
    await expect(page.getByRole('region', { name: 'Memory' }).getByText('not reported')).toHaveCount(0);
    await page.goto('/?scenario=notel&theme=dark&lang=en&mode=expert#/');
    await ready(page);
    await expect(page.getByRole('region', { name: 'Memory' }).getByText('not reported')).toBeVisible();
  });

  test('lists what happened lately, newest first, and links to Activity', async ({ page }) => {
    await open(page, 'ready');
    const card = page.getByRole('region', { name: 'Recent' });

    await expect(card.getByRole('listitem')).toHaveCount(4);
    await expect(card.getByRole('listitem').first()).toContainText('Started Swift 1.5 IQ3_S');
    await card.getByRole('link', { name: 'Show all' }).click();
    expect(await page.evaluate(() => window.location.hash)).toBe('#/activity');
  });
});

test.describe('the page in the window', () => {
  for (const [scenario, theme, lang] of [
    ['ready', 'dark', 'xx'],
    ['notel', 'dark', 'xx'],
    ['lease', 'dark', 'xx'],
    ['empty', 'dark', 'xx'],
    ['ready', 'dark', 'de'],
    ['lease', 'light', 'de'],
  ] as const) {
    test(`${scenario} in ${theme} and ${lang} fits at 1440, 800 and at 200 % zoom, and is clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, scenario, theme, lang);

      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.setViewportSize({ width: 800, height: 520 });
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.setViewportSize({ width: 720, height: 450 });
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }

  test('nothing sticks out of its card, in German and in the pseudo-locale, wide and small', async ({ page }) => {
    for (const lang of ['de', 'xx'] as const) {
      for (const scenario of ['ready', 'notel', 'lease', 'empty', 'failed', 'sleeping']) {
        for (const size of [{ width: 1440, height: 900 }, { width: 800, height: 520 }]) {
          await page.setViewportSize(size);
          await open(page, scenario, 'dark', lang);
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

  test('the key stays masked in every state, and the canary is nowhere in the page', async ({ page }) => {
    for (const scenario of ['ready', 'notel', 'lease', 'empty', 'sleeping', 'failed']) {
      await open(page, scenario);
      expect(await page.content(), scenario).not.toContain(CANARY);
    }
  });
});

// The pictures of the visual protocol: every state in the dark theme, the four mockup states in both
// themes and both languages, and the small, pseudo-locale and zoomed shots of the four that matter.
test.describe('the review shots', () => {
  const states = ['ready', 'notel', 'lease', 'empty'] as const;
  const others = ['loading', 'restoring', 'sleeping', 'failed', 'stopped-by-user', 'daemon-gone'] as const;

  for (const scenario of states) {
    for (const theme of ['dark', 'light'] as const) {
      for (const lang of ['en', 'de'] as const) {
        test(`${scenario} ${theme} ${lang}`, async ({ page }) => {
          await open(page, scenario, theme, lang);
          await settled(page);
          await page.screenshot({ path: shotPath('home', 'home', `${scenario}-${theme}-${lang}`) });
        });
      }
    }
    test(`${scenario} dark xx, small and zoomed`, async ({ page }) => {
      await open(page, scenario, 'dark', 'xx');
      await page.screenshot({ path: shotPath('home', 'home', `${scenario}-dark-xx`) });

      await open(page, scenario, 'dark', 'en');
      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      await page.screenshot({ path: shotPath('home', 'home', `${scenario}-dark-en-small`) });
    });
  }

  for (const scenario of others) {
    test(`${scenario} dark en`, async ({ page }) => {
      await open(page, scenario, 'dark', 'en');
      await settled(page);
      await page.screenshot({ path: shotPath('home', 'home', `${scenario}-dark-en`) });
    });
  }

  test('ready at 200 % zoom', async ({ browser }) => {
    const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2, colorScheme: 'dark' });
    const page = await context.newPage();
    await page.goto('/?scenario=ready&theme=dark&lang=en#/');
    await ready(page);
    await settled(page);
    await page.screenshot({ path: shotPath('home', 'home', 'ready-dark-en-zoom200') });
    await context.close();
  });

  test('the dialog and the menu', async ({ page }) => {
    await open(page, 'lease');
    await button(page, 'Take GPU back').click();
    await settled(page);
    await page.screenshot({ path: shotPath('home', 'home', 'lease-dialog-dark-en') });
  });
});
