import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import type { Dashboard } from '../../api';
import { createI18n } from '../../i18n';
import { recentEvents } from './recent';

const english = createI18n('en');

async function dashboardOf(name: 'ready' | 'lease' | 'failed' | 'empty'): Promise<Dashboard> {
  const { dashboard } = await loadScenario(name);
  if (dashboard === null) throw new Error('no dashboard');
  return dashboard;
}

describe('the recent events of the start page', () => {
  it('lists the newest first, in words, with how long ago', async () => {
    const dashboard = await dashboardOf('ready');
    const items = recentEvents(dashboard, dashboard.sampled_at_ms ?? 0, english);

    expect(items.map((item) => item.title)).toEqual([
      'Started Swift 1.5 IQ3_S',
      'Stopped Borealis 27B',
      'Started Borealis 27B',
      'Background service started',
    ]);
    expect(items[1]?.detail).toBeNull();
    expect(items[0]?.ageMs).toBeGreaterThan(0);
  });

  it('shows a lease as a lent GPU', async () => {
    const dashboard = await dashboardOf('lease');
    const [first] = recentEvents(dashboard, dashboard.sampled_at_ms ?? 0, english);

    expect(first).toMatchObject({ glyph: 'lent', title: 'GPU lent' });
  });

  it('has nothing to list before anything happened', async () => {
    const dashboard = await dashboardOf('empty');

    expect(recentEvents(dashboard, 0, english)).toEqual([]);
  });

  it('words the daemon events of a switch and of an engine that stopped answering in German, never in its English', async () => {
    const dashboard = await dashboardOf('ready');
    const base = { timestamp_ms: (dashboard.sampled_at_ms ?? 0) - 1000, pid: null, model: null };
    const english = {
      unread: 'device memory could not be sampled at stop; waited 5000 ms before starting',
      engine: 'native engine unavailable: /health reports loaded=false; HTTP server remains running',
    };
    const withDaemonWords: Dashboard = {
      ...dashboard,
      events: {
        events: [
          { ...base, id: 92, kind: 'gpu_memory_release_unknown', severity: 'warn', duration_ms: 5000, message: english.unread },
          { ...base, id: 93, kind: 'backend_unavailable', severity: 'error', duration_ms: null, message: english.engine },
        ],
      },
    };

    const items = recentEvents(withDaemonWords, dashboard.sampled_at_ms ?? 0, createI18n('de'));

    expect(items.map((item) => item.title)).toEqual([
      'Die Engine antwortet nicht',
      'Der Grafikspeicher ließ sich beim Stoppen nicht lesen; der Start wartete kurz',
    ]);
    for (const item of items) expect([english.unread, english.engine]).not.toContain(item.detail);
  });

  it('shows an event it does not know only when it is a warning, in the daemon\'s own words', async () => {
    const dashboard = await dashboardOf('ready');
    const base = { id: 90, timestamp_ms: (dashboard.sampled_at_ms ?? 0) - 1000, pid: null, duration_ms: null, model: null };
    const withUnknown: Dashboard = {
      ...dashboard,
      events: {
        events: [
          { ...base, id: 90, kind: 'startup_marker', severity: 'info', message: 'bookkeeping' },
          { ...base, id: 91, kind: 'some_new_kind', severity: 'warn', message: 'something needs a look' },
        ],
      },
    };

    const items = recentEvents(withUnknown, dashboard.sampled_at_ms ?? 0, english);

    expect(items).toEqual([{ id: 91, glyph: 'warn', title: 'something needs a look', detail: null, ageMs: 1000 }]);
  });
});
