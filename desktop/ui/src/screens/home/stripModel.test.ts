import { describe, expect, it } from 'vitest';

import type { Dashboard } from '../../api';
import { loadScenario } from '../../api/fixtureData';
import { SCENARIO_NAMES, type ScenarioName } from '../../api/fixtureOptions';
import { liveStateOf } from '../../app/liveState';
import { createI18n, NBSP, type Language } from '../../i18n';
import { EN_DASH, MIDDLE_DOT } from '../../lib/symbols';
import { headOf } from './headModel';
import { RANGES, speedOf } from './homeData';
import { TTFT_APPROXIMATE, TTFT_WINDOW, stripOf, ttftOf, type StripFigure, type StripModel } from './stripModel';
import { speedRequestsOf } from '../speed/speedRequests';

/** One request as the daemon reports it: only the two figures the median reads are named. */
const request = (ttft_ms: number | null, approximate = false): { ttft_ms: number | null; approximate: boolean } => ({ ttft_ms, approximate });

/** The strip of one scenario, with the live state and the head it reads. `null` where the head stays. */
async function strip(
  name: ScenarioName,
  language: Language = 'en',
  change: (dashboard: Dashboard) => Dashboard = (dashboard) => dashboard,
): Promise<{ readonly live: ReturnType<typeof liveStateOf>; readonly model: StripModel | null }> {
  const scenario = await loadScenario(name);
  const i18n = createI18n(language);
  const dashboard = scenario.dashboard === null ? null : change(scenario.dashboard);
  const live = liveStateOf({ connection: scenario.connection, dashboard, product: scenario.product });
  const { product } = scenario;
  const nowMs = dashboard?.sampled_at_ms ?? 0;
  if (dashboard === null) return { live, model: null };
  const head = headOf({ live, dashboard, product, daemonStopped: false, nowMs }, i18n);
  return {
    live,
    model: stripOf(
      {
        live,
        dashboard,
        head,
        history: scenario.telemetry_history,
        // The requests of a daemon that has no per-request ledger of its own: the
        // dashboard's last requests, which is what the row reads then.
        requests: speedRequestsOf(dashboard.telemetry, null).requests,
        nowMs,
        speedNotReported: dashboard.status.request_telemetry.gap !== null,
      },
      i18n,
    ),
  };
}

/** The strip of a scenario that has one; the states without a strip are tested apart. */
async function shown(name: ScenarioName, language: Language = 'en', change?: (dashboard: Dashboard) => Dashboard): Promise<StripModel> {
  const { model } = await strip(name, language, change);
  if (model === null) throw new Error(`${name} has no strip`);
  return model;
}

/** One figure of the strip, by its id. */
function figure(model: StripModel, id: string): StripFigure {
  const found = model.figures.find((candidate) => candidate.id === id);
  if (found === undefined) throw new Error(`no figure ${id}`);
  return found;
}

const label = (parts: readonly string[]): string => parts.join(` ${MIDDLE_DOT} `);

/** The `lease` scenario with the daemon's own model loaded beside the lease (`status.model` set). */
const loadedLease = (dashboard: Dashboard): Dashboard => ({
  ...dashboard,
  status: { ...dashboard.status, model: dashboard.status.transition?.requested_model ?? null },
});

describe('the median of the first token', () => {
  it('is the median of the window: the middle value, the middle of the two for an even count', () => {
    expect(ttftOf([request(100)])?.ms).toBe(100);
    expect(ttftOf([request(300), request(100), request(200)])?.ms).toBe(200);
    expect(ttftOf([request(100), request(200)])?.ms).toBe(150);
    expect(ttftOf([])).toBeNull();
  });

  it('is nothing when no request reports a time, and counts only the requests that do', () => {
    expect(ttftOf([request(null), request(null)])).toBeNull();
    expect(ttftOf([request(null), request(120), request(null)])).toEqual({ ms: 120, approximate: false, count: 1 });
  });

  it('takes the newest 20 requests, so an old answer cannot move the figure', () => {
    expect(TTFT_WINDOW).toBe(20);
    const old = Array.from({ length: 30 }, () => request(1));
    const fresh = Array.from({ length: 20 }, () => request(100));

    expect(ttftOf([...old, ...fresh])).toEqual({ ms: 100, approximate: false, count: 20 });
  });

  it('says "approximately" when a request of the window is approximate, and stays plain when none is', () => {
    expect(ttftOf([request(100, true)])?.approximate).toBe(true);
    expect(ttftOf([request(100, false), request(200, true)])?.approximate).toBe(true);
    expect(ttftOf([request(100, false), request(200, false)])?.approximate).toBe(false);
  });

  it('is the median of the 18 reported times among the running model\'s last 20 requests', async () => {
    const { dashboard } = await loadScenario('ready');
    const recent = dashboard?.telemetry?.recent_requests ?? [];

    expect(recent).toHaveLength(32);
    expect(ttftOf(recent)).toEqual({ ms: 140, approximate: true, count: 18 });
  });
});

describe('the strip of the running model', () => {
  it('is one row: the name, what the model is, its state with the time it has run', async () => {
    const model = await shown('ready');

    expect(model.name).toBe('Swift 1.5 IQ3_S');
    expect(model.pickable).toBe(true);
    expect(model.sub).toBe(label(['IQ3_S', '32K context', 'Strata']));
    expect(model.pill.glyph).toBe('ready');
    // The uptime of the fixture less the time its loading took: how long it has been ready.
    expect(model.pill.label).toBe(label(['Ready', `59${NBSP}min`]));
    expect(model.bar).toBeNull();
    expect(model.buttons).toEqual(['test', 'stop']);
    expect(model.more).toEqual(['switch', 'restart', 'fallback', 'logs']);
  });

  it('figures: the per-request decode speed, the port\'s hour, the median of the first token', async () => {
    const model = await shown('ready');
    const scenario = await loadScenario('ready');
    const latest = speedOf(scenario.telemetry_history, RANGES.m5).latest;

    expect(latest?.value).toBe(128);
    // AA6: the row shows the engine's own speed per request, token-weighted by the answers, over the
    // requests of the last five minutes — not the newest 5-second sample — and keeps the mark that
    // says this engine inferred its requests from samples. The fixture's requests answer at 128.
    expect(figure(model, 'tps').value).toBe(`${TTFT_APPROXIMATE}${NBSP}128`);
    expect(figure(model, 'tps').tooltip).toContain('over 15 requests');
    expect(figure(model, 'tps').tooltip).toContain('at ~2.9K context');
    expect(figure(model, 'requests').value).toBe('3');
    expect(figure(model, 'requests').label).toBe('Requests · 1 h');
    expect(figure(model, 'ttft').value).toBe(`${TTFT_APPROXIMATE}${NBSP}0.14${NBSP}s`);
    expect(figure(model, 'ttft').note).toBeNull();
  });

  it('says no speed of answers too short for one, and the measured speed of the model where there is one', async () => {
    // Home read "≈ 19 Tokens/s" after one short answer while the card said 426,5 measured.
    const short = (dashboard: Dashboard): Dashboard =>
      dashboard.telemetry === null
        ? dashboard
        : { ...dashboard, telemetry: { ...dashboard.telemetry, recent_requests: dashboard.telemetry.recent_requests.slice(0, 1).map((one) => ({ ...one, output_tokens: 12 })) } };
    const none = await shown('ready', 'en', short);
    expect(figure(none, 'tps').value).toBeNull();
    const measured = await shown('ready', 'en', (dashboard) => {
      const cut = short(dashboard);
      const models = cut.models.models.map((row) =>
        row.key === cut.status.model
          ? { ...row, performance_history: { status: 'ok', history: { sessions: 5, decode_tokens: 9_000, decode_tps: 426.5, prompt_tps: 2_000 } } }
          : row,
      ) as Dashboard['models']['models'];
      return { ...cut, models: { ...cut.models, models } };
    });
    expect(figure(measured, 'tps').value).toBe('427');
    expect(figure(measured, 'tps').tooltip).toContain('too short');
  });

  it('names the window of the first token in the figure\'s tooltip, in both languages', async () => {
    const en = figure(await shown('ready'), 'ttft');
    const de = figure(await shown('ready', 'de'), 'ttft');

    expect(en.tooltip).toContain('20');
    expect(de.tooltip).toContain('20');
    expect(de.tooltip).not.toBe(en.tooltip);
  });

  it('of an engine that reports nothing keeps the requests the port counts, and says why the rest is empty', async () => {
    const model = await shown('notel');

    expect(model.name).toBe('Cinder 27B');
    expect(model.sub).toBe(label(['AWQ 4-bit', '27B', '256K context', 'vLLM']));
    expect(figure(model, 'tps').value).toBeNull();
    expect(figure(model, 'tps').note).toBe('not reported');
    expect(figure(model, 'ttft').value).toBeNull();
    expect(figure(model, 'ttft').note).toBe('not reported');
    expect(figure(model, 'requests').value).toBe('7');
  });

  it('of a model that loads puts the percent in the pill and a thin bar under the row, with Cancel alone', async () => {
    const model = await shown('loading');

    expect(model.pill.glyph).toBe('loading');
    expect(model.pill.label).toBe(label(['Loading', `50${NBSP}%`]));
    expect(model.bar).toBe(50);
    expect(model.buttons).toEqual(['cancel']);
    expect(model.more).toEqual(['logs']);
    expect(model.pickable).toBe(false);
    for (const id of ['tps', 'ttft']) expect(figure(model, id).note, id).not.toBeNull();
    // The port counts requests in every state, so this figure has a number while the model loads.
    expect(figure(model, 'requests').value).toBe('0');
  });

  it('of a model that sleeps, is lent or has failed: its state, its reason, its one way out', async () => {
    const sleeping = await shown('sleeping');
    expect(sleeping.pill.label).toBe(label(['Sleeping', 'memory saved']));
    expect(sleeping.buttons).toEqual(['wake']);
    expect(sleeping.primary).toBe('wake');
    expect(sleeping.more).toEqual(['switch', 'fallback', 'logs']);
    expect(figure(sleeping, 'tps').note).toBe('asleep');
    expect(figure(sleeping, 'ttft').note).toBe('asleep');

    // The card lent while the daemon's own model is loaded (`status.model`): the model stays the
    // row's name. When none is loaded the page head stays instead (below, and `borrower.test.ts`).
    const lease = await shown('lease', 'en', loadedLease);
    expect(lease.pill.label).toMatch(new RegExp(`^GPU lent ${MIDDLE_DOT} to render-job ${MIDDLE_DOT} \\d+${NBSP}min$`));
    expect(lease.pickable).toBe(false);
    expect(lease.buttons).toEqual(['takeBack']);
    expect(figure(lease, 'tps').note).toBe('paused');
    expect(figure(lease, 'ttft').note).toBe('paused');

    const failed = await shown('failed');
    expect(failed.pill.label).toBe(label(['Failed', 'stopped unexpectedly']));
    expect(failed.buttons).toEqual(['retry', 'logs']);
    expect(failed.primary).toBe('retry');
    expect(failed.more).toEqual(['fallback']);
  });

  it('of a model that stands stopped names the model a start would load, and offers the start', async () => {
    const model = await shown('stopped-by-user');

    expect(model.name).toBe('Aster 35B-A3B');
    expect(model.pickable).toBe(true);
    expect(model.buttons).toEqual(['start']);
    expect(model.more).toEqual(['switch', 'fallback', 'logs']);
    expect(model.pill.label).toBe(label(['Stopped', 'on purpose']));
  });

  it('is not drawn where no model is in play, nor where a borrower holds the card: there the page head stays', async () => {
    for (const name of ['empty', 'daemon-gone', 'borrower'] as const) {
      const { live, model } = await strip(name);

      expect(model, `${name} (${live.kind})`).toBeNull();
    }
  });
});

describe('the sub line joins only the parts it has (AA1)', () => {
  it('leaves out the parameter size a name does not carry, and stands no empty part between two dots', async () => {
    // Ember Flash: a quant, no parameter size in the name, a context, an engine. A part the catalog
    // has nothing for is left out, not carried as an empty one — no "IQ2_S · · 256K context".
    const model = await shown('strata');

    expect(model.sub).toBe(label(['IQ2_S', '256K context', 'PolyStrata']));
  });

  it('says the same in German', async () => {
    const model = await shown('strata', 'de');

    expect(model.sub).toBe(label(['IQ2_S', '256K Kontext', 'PolyStrata']));
  });
});

describe('the strip in both languages', () => {
  const states: readonly (readonly [ScenarioName, ((dashboard: Dashboard) => Dashboard) | undefined])[] = [
    ['ready', undefined],
    ['notel', undefined],
    ['loading', undefined],
    ['restoring', undefined],
    ['sleeping', undefined],
    ['lease', loadedLease],
    ['failed', undefined],
    ['stopped-by-user', undefined],
  ];

  it('says every part in its own language, and every empty figure names its reason', async () => {
    for (const [name, change] of states) {
      const en = await shown(name, 'en', change);
      const de = await shown(name, 'de', change);

      for (const [language, model] of [['en', en], ['de', de]] as const) {
        expect(model.name, `${name} ${language}`).not.toBe('');
        expect(model.pill.label, `${name} ${language}`).not.toBe('');
        for (const words of [model.sub, model.pill.label, ...model.figures.flatMap((f) => [f.label, f.tooltip, f.note])]) {
          expect(words ?? '', `${name} ${language}`).not.toContain('{');
        }
        for (const f of model.figures) {
          expect(f.label, `${name} ${language} ${f.id}`).not.toBe('');
          // Nothing is shown as a number that was not measured: an empty figure says why.
          if (f.value === null) expect(f.note, `${name} ${language} ${f.id}`).not.toBeNull();
        }
      }

      // The German is written, not the English left standing: the state and the figures read differently.
      expect(de.pill.label, name).not.toBe(en.pill.label);
      expect(de.figures.map((f) => f.label), name).not.toEqual(en.figures.map((f) => f.label));
    }
  });

  it('stands a figure with no number as an en dash, never as a zero', async () => {
    for (const [name, change] of states) {
      const model = await shown(name, 'en', change);

      for (const f of model.figures) {
        if (f.value === null) expect(f.display, `${name} ${f.id}`).toBe(EN_DASH);
        else expect(f.display, `${name} ${f.id}`).not.toBe(EN_DASH);
      }
    }
  });

  it('offers no manual sleep in any state, as the head never did (T-097)', async () => {
    for (const name of SCENARIO_NAMES) {
      const { model } = await strip(name);
      if (model === null) continue;
      const entries: readonly string[] = [...model.buttons, ...model.more];

      expect(entries, name).not.toContain('sleep');
    }
  });
});
