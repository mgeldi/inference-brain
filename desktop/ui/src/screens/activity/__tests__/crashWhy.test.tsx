import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { ReactNode } from 'react';

import type { Dashboard } from '../../../api';
import { loadScenario } from '../../../api/fixtureData';
import { createI18n, type Language } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { EventsCard } from '../EventsCard';
import { eventRows, type EventRow } from '../events';

// Activity says what the daemon did, and a crash is the one row a person wants to ask about. The
// "Why?" sits on the crash rows only — a row per crash, not a button on every row — and only when
// the window has a crash folder to read.

const noop = (): void => undefined;
const en = createI18n('en');

function draw(node: ReactNode, language: Language = 'en'): string {
  return renderToStaticMarkup(<I18nProvider language={language}>{node}</I18nProvider>);
}

async function dashboardOf(name: 'failed' | 'ready'): Promise<Dashboard> {
  const scenario = await loadScenario(name);
  if (scenario.dashboard === null) throw new Error(`the ${name} scenario has no dashboard`);
  return scenario.dashboard;
}

const ROWS: readonly EventRow[] = [
  { id: 3, atMs: 1_700_000_000, severity: 'error', glyph: 'error', title: 'Aster 35B-A3B stopped unexpectedly', detail: null, crash: true },
  { id: 2, atMs: 1_700_000_000, severity: 'info', glyph: 'ready', title: 'Aster 35B-A3B is ready', detail: null, crash: false },
  { id: 1, atMs: 1_700_000_000, severity: 'warn', glyph: 'warn', title: 'Memory check', detail: 'need 24.6 GiB free', crash: false },
];

/** How often a label stands as its own text. The labels carry a `?`, so they are escaped for the match. */
const count = (html: string, label: string): number =>
  (html.match(new RegExp(`>${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}<`, 'g')) ?? []).length;

describe('the crash rows of Activity are the rows that carry a "Why?"', () => {
  it('marks the row of an unexpected exit, and no other row', async () => {
    const rows = eventRows(await dashboardOf('failed'), en);
    const crashes = rows.filter((row) => row.crash);

    expect(crashes.map((row) => row.id)).toEqual(rows.filter((row) => row.title.includes('stopped unexpectedly')).map((row) => row.id));
    expect(crashes).toHaveLength(1);
    // The flag stands on exactly the rows whose title says the model stopped on its own, and on no other.
    expect(rows.map((row) => row.crash)).toEqual(rows.map((row) => row.title.includes('stopped unexpectedly')));
  });

  it('marks nothing in a scenario with no crash', async () => {
    const rows = eventRows(await dashboardOf('ready'), en);

    expect(rows.filter((row) => row.crash)).toEqual([]);
  });
});

describe('the events card offers the reason on a crash row', () => {
  it('draws one "Why?" for the crash row and none for the others', () => {
    const html = draw(<EventsCard rows={ROWS} nowMs={1_700_000_003_000} onWhy={noop} />);

    expect(count(html, en.t('crash.why'))).toBe(1);
    expect(html).toContain('Aster 35B-A3B stopped unexpectedly');
    expect(html).toContain('Memory check');
  });

  it('says it in German', () => {
    const german = draw(<EventsCard rows={ROWS} nowMs={1_700_000_003_000} onWhy={noop} />, 'de');

    expect(count(german, createI18n('de').t('crash.why'))).toBe(1);
    expect(german).toContain('>Warum?<');
  });

  it('draws no "Why?" for a window with no crash folder to read', () => {
    const html = draw(<EventsCard rows={ROWS} nowMs={1_700_000_003_000} onWhy={null} />);

    expect(count(html, en.t('crash.why'))).toBe(0);
    expect(html).toContain('Aster 35B-A3B stopped unexpectedly');
  });
});
