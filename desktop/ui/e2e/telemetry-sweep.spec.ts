import { readFileSync, readdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Page } from '@playwright/test';

import { ready, settled } from './helpers.ts';

// T-094 against the real DTOs (Task 26): an engine can report no request figures, and then the
// screens say why and show what the gateway counted instead. This sweep opens every scenario on every
// screen that can speak of requests and fails when a screen prints a bare "no requests" (or "0
// requests"): the sentence that would tell a person nothing happened while the model is busy. It runs
// on whatever the scenarios hold, so a scenario added later is swept without a change here.

const SCENARIOS = resolve(import.meta.dirname, '../src/api/scenarios');

interface ScenarioFile {
  readonly scenario: string;
  readonly dashboard: {
    readonly status: {
      readonly state: string;
      readonly request_telemetry: { readonly gap: { readonly code: string } | null; readonly gateway: { readonly started: number } };
    };
  } | null;
}

function scenarios(): readonly ScenarioFile[] {
  return readdirSync(SCENARIOS)
    .filter((name) => name.endsWith('.json'))
    .sort()
    .map((name) => JSON.parse(readFileSync(resolve(SCENARIOS, name), 'utf8')) as ScenarioFile);
}

/** The screens that show requests, counts or an engine's figures. */
const SCREENS = [
  { route: '/', name: 'Home' },
  { route: '/models', name: 'Models' },
  { route: '/models/aster-35b-a3b', name: 'Model detail' },
  { route: '/roles', name: 'Roles' },
  { route: '/engines', name: 'Engines' },
  { route: '/activity', name: 'Activity' },
  { route: '/settings', name: 'Settings' },
] as const;

/** A sentence that says nothing happened, bare: it names no reason and no count. */
const BARE: readonly RegExp[] = [/\bno requests\b/i, /\b(0|zero) requests\b/i, /\bkeine anfragen\b/i, /\b0 anfragen\b/i];

async function textOf(page: Page, scenario: string, route: string, lang: 'en' | 'de'): Promise<string> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=${scenario}&lang=${lang}&theme=dark#${route}`);
  await ready(page);
  // A lazy screen (Engines, Roles, Settings, Activity, Energy) arrives as its own chunk after the app is
  // ready: wait until the main region holds the screen's heading before reading its text.
  await page.waitForFunction(() => (document.querySelector('#main')?.textContent ?? '').trim().length > 0);
  await settled(page);
  // The cards that pull their own reads (Activity's counters) have answered after a frame or two.
  await page.waitForTimeout(150);
  return page.locator('body').innerText();
}

test('no_screen_prints_a_bare_no_requests_when_telemetry_is_unavailable', async ({ page }) => {
  // A sweep of every scenario, language and screen: more than the default 30 s on a loaded machine.
  test.setTimeout(90_000);
  const files = scenarios();
  const silent = files.filter((file) => file.dashboard?.status.request_telemetry.gap != null && file.dashboard.status.state === 'running');
  // The scenario of an engine that reports no figures is among them, or the sweep guards nothing.
  expect(silent.map((file) => file.scenario)).toContain('notel');

  const found: string[] = [];
  for (const file of files) {
    const languages = silent.includes(file) ? (['en', 'de'] as const) : (['en'] as const);
    for (const lang of languages) {
      for (const screen of SCREENS) {
        const text = await textOf(page, file.scenario, screen.route, lang);
        for (const pattern of BARE) {
          const hit = pattern.exec(text);
          if (hit !== null) found.push(`${file.scenario} / ${screen.name} / ${lang}: "${hit[0]}"`);
        }
      }
    }
  }
  expect(found).toEqual([]);
});

test('the screens that count requests name the reason of an engine with no figures, in both languages', async ({ page }) => {
  const reason: Readonly<Record<'en' | 'de', RegExp>> = {
    en: /does not read this engine's request figures/,
    de: /liest die Anfragezahlen dieser Engine noch nicht/,
  };
  const row: Readonly<Record<'en' | 'de', RegExp>> = { en: /Reports no speed/, de: /Meldet kein Tempo/ };
  for (const lang of ['en', 'de'] as const) {
    for (const route of ['/', '/activity']) {
      expect(await textOf(page, 'notel', route, lang), `${route} ${lang}`).toMatch(reason[lang]);
    }
    expect(await textOf(page, 'notel', '/engines', lang), `engines ${lang}`).toMatch(row[lang]);
  }
});

test('a model whose engine reports figures is never described as one that does not', async ({ page }) => {
  for (const route of ['/', '/activity']) {
    const text = await textOf(page, 'ready', route, 'en');
    expect(text, route).not.toMatch(/reports no speed|Reports no speed|reports no request figures/);
  }
});
