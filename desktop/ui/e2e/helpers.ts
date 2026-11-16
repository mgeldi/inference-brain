import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import { expect, type Page } from '@playwright/test';

import { fixtureQuery, type FixtureOptions } from '../src/api/fixtureOptions.ts';

/** Where review screenshots go (target/ is ignored by git): <run>/<screen>-<scenario>-<theme>-<lang>.png. */
export const SHOTS_ROOT = resolve(import.meta.dirname, '../../../target/desktop-shots');

/** The path of a review screenshot of `screen` in the run `run`; the directory is made. */
export function shotPath(run: string, screen: string, name: string): string {
  const directory = resolve(SHOTS_ROOT, run);
  mkdirSync(directory, { recursive: true });
  return resolve(directory, `${screen}-${name}.png`);
}

/** The address of the fixture page for `options`. */
export function fixtureUrl(options: FixtureOptions): string {
  return `/${fixtureQuery(options)}`;
}

export interface Watch {
  /** Console warnings and errors, and uncaught page errors. */
  readonly problems: string[];
  /** Requests to anything but the page's own origin; each is aborted. */
  readonly foreign: string[];
}

/**
 * Starts listening on `page`: records what the page reports, and blocks and records every request
 * outside its own origin. Call it before `goto`.
 */
export async function watch(page: Page, origin: string): Promise<Watch> {
  const seen: Watch = { problems: [], foreign: [] };
  page.on('console', (message) => {
    if (message.type() === 'error' || message.type() === 'warning') seen.problems.push(message.text());
  });
  page.on('pageerror', (error) => seen.problems.push(error.message));
  await page.route('**/*', async (route) => {
    const url = route.request().url();
    if (url.startsWith(`${origin}/`) || url.startsWith('data:') || url.startsWith('blob:')) {
      await route.continue();
    } else {
      seen.foreign.push(url);
      await route.abort();
    }
  });
  return seen;
}

/** Waits until the fixture page has started its API and the app has read its preferences and drawn. */
export async function ready(page: Page): Promise<void> {
  await page.waitForSelector('html[data-fixture-ready="true"]');
  await page.waitForSelector('html[data-app-ready="true"]');
}

interface FixtureProbe {
  readonly calls: readonly string[];
  push(event: unknown): void;
  refuseNext(refusal: { words: string; how: 'rejection' | 'job'; shell?: string; result?: unknown } | null): void;
  setScenario(name: string): Promise<void>;
  readonly shell: { quit(): Promise<void>; hide(): Promise<void> };
}

/** Makes the shell say something the scenarios do not: a notice, a lost connection, a quit. */
export function push(page: Page, event: unknown): Promise<void> {
  return page.evaluate((payload) => {
    (Reflect.get(window, 'ibFixture') as FixtureProbe).push(payload);
  }, event);
}

/**
 * The product service says it has no recipe for `backends` on this system: their route in the engine ranking is
 * `adopt`, as it is on a system the recipes do not cover. The scenarios' Linux PC builds Edge0, PolyStrata and NInfer
 * itself, so a test of the adopt route needs this.
 */
export async function sayAdopt(page: Page, backends: readonly string[]): Promise<void> {
  const snapshot = await page.evaluate(() => (Reflect.get(window, 'ibFixture') as { productSnapshot(): Promise<Record<string, unknown>> }).productSnapshot());
  const ranking = snapshot.engine_ranking as { engines: { backend: string; route: unknown }[] };
  const engines = ranking.engines.map((engine) => (backends.includes(engine.backend) ? { ...engine, route: { kind: 'adopt' } } : engine));
  await push(page, { kind: 'product', snapshot: { ...snapshot, engine_ranking: { ...ranking, engines } } });
}

/**
 * Scripts the daemon's refusal of the next mutation (a start, a lease take-back, a daemon start, a
 * sample): `rejection` is the command itself failing, `job` is the accepted command's job failing.
 */
export function refuseNext(page: Page, words: string, how: 'rejection' | 'job' = 'rejection', shell?: string, result?: unknown): Promise<void> {
  return page.evaluate(
    (refusal) => {
      (Reflect.get(window, 'ibFixture') as FixtureProbe).refuseNext(refusal);
    },
    { words, how, ...(shell === undefined ? {} : { shell }), ...(result === undefined ? {} : { result }) },
  );
}

/** The calls with no visible effect that the page has made so far (`shell.openLogs`, `prefs.set`, ...). */
export function calls(page: Page): Promise<string[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'ibFixture') as FixtureProbe).calls]);
}

/**
 * Delays every action the page sends from now on by `delayMs` milliseconds, so that a view can be
 * read while a call has not answered: the buttons of the page say they are busy, and nothing else
 * can be pressed. The fixture only records the names of its calls, so the actions are recorded here.
 */
export async function slowCalls(page: Page, delayMs = 1500): Promise<void> {
  await page.evaluate((delay) => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'ibSent', sent);
    const dispatch = api.dispatch.bind(api);
    api.dispatch = async (action) => {
      sent.push(action);
      if (delay > 0) await new Promise((resolve) => setTimeout(resolve, delay));
      return dispatch(action);
    };
  }, delayMs);
}

/** The actions the page sent since `slowCalls`, in order. */
export function sentCalls(page: Page): Promise<unknown[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'ibSent') as unknown[])]);
}

/** Plays another scenario as if the daemon had changed. */
export function playScenario(page: Page, name: string): Promise<void> {
  return page.evaluate((scenario) => (Reflect.get(window, 'ibFixture') as FixtureProbe).setScenario(scenario), name);
}

/** The fixture's own shell calls, as a button of the page would make them. */
export function shellCall(page: Page, name: 'quit' | 'hide'): Promise<void> {
  return page.evaluate((call) => (Reflect.get(window, 'ibFixture') as FixtureProbe).shell[call](), name);
}

/** How far the page is wider than its window, in pixels; zero or less is no horizontal overflow. */
export function overflow(page: Page): Promise<number> {
  return page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
}

/** Waits until the animations that end have ended (a dialog that is still fading in has no honest contrast). */
export function settled(page: Page): Promise<void> {
  return page.evaluate(async () => {
    const ending = document.getAnimations().filter((animation) => animation.effect?.getComputedTiming().iterations !== Infinity);
    await Promise.all(ending.map((animation) => animation.finished.catch(() => undefined)));
  });
}

/** The axe violations of the page that are serious or critical, as `rule (impact): target`. */
export async function seriousViolations(page: Page): Promise<string[]> {
  const results = await new AxeBuilder({ page }).analyze();
  return results.violations
    .filter((violation) => violation.impact === 'serious' || violation.impact === 'critical')
    .map((violation) => `${violation.id} (${violation.impact ?? '?'}): ${violation.nodes.map((n) => n.target.join(' ')).join(', ')}`);
}

/**
 * On the recommendation step (the second step of the setup): "Choose manually", the button before the
 * primary one, which leads into the engine step. Found by its place, which no language changes.
 */
export async function chooseManually(page: Page): Promise<void> {
  const buttons = page.locator('footer').getByRole('button');
  await expect(buttons).toHaveCount(3);
  await buttons.nth(1).click();
}
