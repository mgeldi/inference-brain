import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../../api/fixtureData';
import type { Dashboard } from '../../../api';
import { LOGS_ONLY, wordsOf, type EventIcon } from '../../../app/eventWords';
import { EVENT_KINDS } from './kinds';
import { GLYPH_NAMES, turns } from '../../../components/state/glyphs';
import { createI18n, de as deCatalog, en as enCatalog, type Catalog } from '../../../i18n';
import { recentEvents } from '../../home/recent';
import { eventRows } from '../events';

// AA2 (owner findings 2026-11-05): the events a person is shown have words of their own, from the
// typed kind, in both languages, and an icon that follows the meaning. What is an internal
// diagnostic (a startup marker, where a process was placed, the per-request bookkeeping of the port)
// is no event at all: it stays in the logs. A row whose event has finished never spins.

const en = createI18n('en');
const de = createI18n('de');
const DAEMON_LINE = 'startup_marker=ready elapsed_ms=12773';
const ICONS: readonly EventIcon[] = ['info', 'warn', 'error'];

/** A dashboard of the `ready` scenario, with one event per kind the daemon knows, all at info. */
async function dashboardOfAllKinds(): Promise<Dashboard> {
  const scenario = await loadScenario('ready');
  if (scenario.dashboard === null) throw new Error('no dashboard');
  const at = scenario.dashboard.sampled_at_ms ?? 0;
  return {
    ...scenario.dashboard,
    events: {
      events: EVENT_KINDS.map((kind, index) => ({
        id: index + 1,
        timestamp_ms: at - (EVENT_KINDS.length - index) * 1000,
        kind,
        severity: 'info',
        message: DAEMON_LINE,
        model: 'aster-35b-a3b',
        pid: 4242,
        duration_ms: 1900,
      })),
    },
  };
}

/** The leaf of a catalog at `key` (`activity.events.kinds.lease_on`), as the compiler sees it. */
function leaf(catalog: Catalog, key: string): string {
  const found = key.split('.').reduce<unknown>((node, part) => (node as Record<string, unknown>)[part] ?? undefined, catalog);
  return typeof found === 'string' ? found : '';
}

describe('every kind of the daemon\'s event log', () => {
  it('names the kinds the daemon says, each once', () => {
    for (const kind of ['model_started', 'switched', 'prompt_cache_restored', 'startup_marker', 'backend_scoped', 'prompt_cache_writeback_unavailable', 'gpu_lease_acquired', 'gateway_auth_rejected']) {
      expect(EVENT_KINDS, kind).toContain(kind);
    }
    expect(new Set(EVENT_KINDS).size).toBe(EVENT_KINDS.length);
  });

  it('has words of its own and an icon, English and German, in every kind that is shown', () => {
    const findings: string[] = [];
    for (const kind of EVENT_KINDS) {
      const words = wordsOf(kind);
      if (words === undefined) {
        if (!LOGS_ONLY.includes(kind)) findings.push(`${kind}: neither words nor logs-only`);
        continue;
      }
      const english = leaf(enCatalog, words.title);
      const german = leaf(deCatalog, words.title);
      if (english === '') findings.push(`${kind}: no English words for ${words.title}`);
      if (german === '') findings.push(`${kind}: no German words for ${words.title}`);
      if (english === german) findings.push(`${kind}: the German repeats the English`);
      if (!ICONS.includes(words.icon) && !(GLYPH_NAMES as readonly string[]).includes(words.icon)) findings.push(`${kind}: an icon the window cannot draw`);
    }
    expect(findings).toEqual([]);
  });

  it('reads as the window\'s words in the events card, in both languages, never as the daemon\'s line', async () => {
    const dashboard = await dashboardOfAllKinds();
    for (const language of ['en', 'de'] as const) {
      const raw = eventRows(dashboard, createI18n(language)).filter((row) => row.title.includes(DAEMON_LINE) || (row.detail ?? '').includes(DAEMON_LINE));
      expect(raw.map((row) => row.title), language).toEqual([]);
    }
  });

  it('never spins, because every event has finished', async () => {
    const dashboard = await dashboardOfAllKinds();
    const spinning = eventRows(dashboard, en)
      .filter((row) => row.glyph !== 'info' && row.glyph !== 'warn' && row.glyph !== 'error' && turns(row.glyph))
      .map((row) => row.title);
    expect(spinning).toEqual([]);
  });

  it('keeps the moon for sleeping and waking, and gives the rest an icon of its own meaning', () => {
    const moons = EVENT_KINDS.filter((kind) => wordsOf(kind)?.icon === 'sleeping').sort();
    // Sleeping and waking, and nothing else: the owner's finding was a moon on an info line.
    expect(moons).toEqual(['hibernation_blocked', 'hibernation_wake', 'model_hibernated']);
    const checks = EVENT_KINDS.filter((kind) => wordsOf(kind)?.icon === 'ready');
    for (const kind of ['model_started', 'switched', 'started', 'backend_ready', 'lease_resumed', 'host_performance_restored']) {
      expect(checks, kind).toContain(kind);
    }
    expect(wordsOf('prompt_cache_restored')?.icon).toBe('info');
    expect(wordsOf('prompt_cache_saved')?.icon).toBe('info');
    // WIN-261: a save the engine refused is a warning, never "memory saved".
    expect(wordsOf('prompt_cache_saved', 'warn')).toEqual({ icon: 'warn', title: 'activity.events.kinds.conversationNotSaved' });
    expect(wordsOf('model_stopped')?.icon).toBe('stopped');
    expect(wordsOf('model_exited_unexpected')?.icon).toBe('failed');
  });
});

describe('the internal diagnostics', () => {
  it('are named by kind, and none of them has words a person could read', () => {
    for (const kind of [
      'startup_marker',
      'backend_scoped',
      'prompt_cache_writeback_unavailable',
      'gateway_request_routed',
      'gateway_slots_admitted',
      'gateway_client_disconnected',
      'prompt_cache_staged',
      'conversation_prepared',
      'context_probe_started',
      'crash_bundle_staging_swept',
      'model_history_unavailable',
      // The service's own steps, the sidecar's process life, a socket's counting, a ledger file:
      // machinery, decided per kind in `app/eventWords.ts` and listed in the report.
      'initialized',
      'shutdown',
      'approval_stopped',
      'gateway_accept_error',
      'crash_log_write_failed',
      'energy_clock_ahead',
    ]) {
      expect(LOGS_ONLY, kind).toContain(kind);
      expect(wordsOf(kind), kind).toBeUndefined();
    }
  });

  it('is listed nowhere: not in the events card, not on the start page', async () => {
    const dashboard = await dashboardOfAllKinds();
    const shown = EVENT_KINDS.length - LOGS_ONLY.length - 1; // The stop and unload form one row.
    expect(eventRows(dashboard, en)).toHaveLength(shown);
    const at = dashboard.sampled_at_ms ?? 0;
    const recent = recentEvents(dashboard, at, en);
    expect(recent.length).toBeGreaterThan(0);
    expect(recent.every((item) => !item.title.includes(DAEMON_LINE))).toBe(true);
  });

  it('is shown when the daemon reports it as an error, with the error icon and the daemon\'s sentence', async () => {
    const scenario = await loadScenario('ready');
    if (scenario.dashboard === null) throw new Error('no dashboard');
    const at = scenario.dashboard.sampled_at_ms ?? 0;
    const dashboard: Dashboard = {
      ...scenario.dashboard,
      events: {
        events: [{ id: 900, timestamp_ms: at, kind: 'startup_marker', severity: 'error', message: DAEMON_LINE, model: null, pid: null, duration_ms: null }],
      },
    };
    const [row] = eventRows(dashboard, en);
    expect(row).toMatchObject({ glyph: 'error', severity: 'error', title: DAEMON_LINE });
  });
});

describe('the events of a fresh model start', () => {
  /** The daemon's own events of one start, as `readiness`, the log watcher and the cache record them. */
  function startEvents(at: number): Dashboard['events'] {
    const events = [
      { id: 1, timestamp_ms: at - 20_000, kind: 'daemon_started_idle', severity: 'info', message: 'daemon started without a model', model: null, pid: null, duration_ms: null },
      { id: 2, timestamp_ms: at - 14_000, kind: 'model_started', severity: 'info', message: 'started model=aster-35b-a3b preset=balanced port=8081 pid=4242', model: 'aster-35b-a3b', pid: 4242, duration_ms: 12773 },
      { id: 3, timestamp_ms: at - 13_900, kind: 'startup_marker', severity: 'info', message: 'startup_marker=ready elapsed_ms=12773', model: 'aster-35b-a3b', pid: 4242, duration_ms: null },
      {
        id: 4,
        timestamp_ms: at - 13_800,
        kind: 'backend_scoped',
        severity: 'info',
        message: 'aster-35b-a3b (pid 4242) runs in its own systemd scope inference-brain-backend-4242.scope',
        model: 'aster-35b-a3b',
        pid: 4242,
        duration_ms: null,
      },
      { id: 5, timestamp_ms: at - 12_000, kind: 'prompt_cache_restored', severity: 'info', message: 'aster-35b-a3b state=restored bytes=1843200 elapsed_ms=1900', model: 'aster-35b-a3b', pid: 4242, duration_ms: 1900 },
      { id: 6, timestamp_ms: at - 11_900, kind: 'prompt_cache_writeback_unavailable', severity: 'info', message: 'this Strata build saves the conversation memory synchronously (the faster way is not qualified for it)', model: 'aster-35b-a3b', pid: null, duration_ms: null },
    ];
    return { events };
  }

  /** The German rows of the events card, over the fresh-start events. */
  async function germanRows(): Promise<readonly { readonly id: number; readonly title: string; readonly detail: string | null; readonly glyph: string }[]> {
    const scenario = await loadScenario('ready');
    if (scenario.dashboard === null) throw new Error('no dashboard');
    const at = scenario.dashboard.sampled_at_ms ?? 0;
    const dashboard: Dashboard = { ...scenario.dashboard, events: startEvents(at) };
    return eventRows(dashboard, de).map((row) => ({ id: row.id, title: row.title, detail: row.detail, glyph: row.glyph }));
  }

  it('says in words what the memory event did, with the figure the event carries, and the info icon', async () => {
    const row = (await germanRows()).find((candidate) => candidate.id === 5);
    expect(row?.title).toBe('Letztes Gespräch wiederhergestellt');
    expect(row?.detail).toBe('Gesprächsgedächtnis in 1,9\u00A0s');
    expect(row?.glyph).toBe('info');
  });

  it('lists nothing of the daemon\'s bookkeeping: no marker, no scope, no build note', async () => {
    const rows = await germanRows();
    // Newest first, and only the three rows a person is meant to read.
    expect(rows.map((row) => row.id)).toEqual([5, 2, 1]);
    const words = rows.map((row) => `${row.title} ${row.detail ?? ''}`);
    expect(words.every((line) => !line.includes('elapsed_ms'))).toBe(true);
    expect(words.every((line) => !line.includes('scope'))).toBe(true);
    expect(words.every((line) => !line.includes('synchron'))).toBe(true);
  });

  it('writes the start of a model as a green check, with the time it took', async () => {
    const row = (await germanRows()).find((candidate) => candidate.id === 2);
    expect(row?.glyph).toBe('ready');
    expect(row?.title).toBe('Aster 35B-A3B gestartet');
    expect(row?.detail).toContain('12\u00A0s');
  });
});
