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
      'Started Aster 35B-A3B',
      'Stopped Borealis 27B',
      'Started Borealis 27B',
      'Background service started',
    ]);
    expect(items[1]?.detail).toBe('ran for 55\u00A0min');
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
