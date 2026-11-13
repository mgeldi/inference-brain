import { describe, expect, it } from 'vitest';

import type { Dashboard, ModelRow } from '../../api';
import { loadScenario } from '../../api/fixtureData';
import { withSteadyFits } from '../steadyFit';

// WIN-163: while a model loads the daemon serves its list for a moment without a verdict; each card
// keeps the verdict it had for the same file instead of flickering "Not judged yet".

async function ready(): Promise<Dashboard> {
  const loaded = await loadScenario('ready');
  if (loaded.dashboard === null) throw new Error('this scenario has a dashboard');
  return loaded.dashboard;
}

function withRows(dashboard: Dashboard, change: (row: ModelRow) => ModelRow): Dashboard {
  return { ...dashboard, models: { ...dashboard.models, models: dashboard.models.models.map(change) } };
}

describe('a verdict that is being worked out again', () => {
  it('stays the last one for the same file, and gives way to the next verdict served', async () => {
    const before = await ready();
    const judged = before.models.models.find((row) => row.fit !== null && row.fit.verdict !== 'unknown');
    if (judged === undefined) throw new Error('the scenario judges a row');
    const loading = withRows(before, (row) => ({ ...row, fit: null }));
    const kept = withSteadyFits(loading, before);
    expect(kept.models.models.find((row) => row.key === judged.key)?.fit).toEqual(judged.fit);

    const unknown = withRows(before, (row) => (row.fit === null ? row : { ...row, fit: { ...row.fit, verdict: 'unknown' } }));
    expect(withSteadyFits(unknown, before).models.models.find((row) => row.key === judged.key)?.fit).toEqual(judged.fit);

    // A new verdict replaces it at once, and a row whose file changed reads as served.
    expect(withSteadyFits(before, kept)).toBe(before);
    const replaced = withRows(loading, (row) => (row.key === judged.key ? { ...row, artifact_bytes: (row.artifact_bytes ?? 0) + 1 } : row));
    expect(withSteadyFits(replaced, before).models.models.find((row) => row.key === judged.key)?.fit).toBeNull();
  });

  it('leaves the first sample as it came', async () => {
    const first = await ready();
    expect(withSteadyFits(first, null)).toBe(first);
  });
});
