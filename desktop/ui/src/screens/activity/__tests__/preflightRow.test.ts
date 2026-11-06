// The memory check's row of the events list, in the window's language. The daemon says the warning
// as one English sentence (`launcher::preflight::Preflight::report`); the event also carries the
// figures it was written from (`preflight_facts`, docs/control-api.md), and the window words those
// with the same sentences the preflight modal uses (`screens/preflight/words.ts`). An event of an
// older daemon has no figures, and then the row keeps showing the daemon's sentence. The start
// page's "Recent" card shows the same detail and is checked the same way.
import { describe, expect, it } from 'vitest';

import { EventsSchema } from '../../../api/schemas';
import { loadScenario } from '../../../api/fixtureData';
import type { PreflightFacts } from '../../../api/preflight';
import type { Dashboard } from '../../../api';
import { createI18n } from '../../../i18n';
import { recentEvents } from '../../home/recent';
import { eventRows } from '../events';

const en = createI18n('en');
const de = createI18n('de');

/** The words with the no-break space between a figure and its unit read as a plain space. */
const plain = (text: string): string => text.replaceAll(' ', ' ');

/** The mockup's numbers, the ones the modal's own test uses: a 32 GB card, 24.6 GB needed, 22.7 GB free for it. */
function facts(figures: Partial<PreflightFacts> = {}): PreflightFacts {
  return {
    model: 'aster-35b-a3b',
    estimate_mib: 25_190,
    available_mib: 23_245,
    weights_mib: 16_896,
    vram_total_mib: 32_768,
    ram_total_mib: 94_208,
    engine_holds_mib: 5_523,
    ...figures,
  };
}

type Event = NonNullable<Dashboard['events']>['events'][number];

/** The daemon's sentence of the check, in its English, as an older event has nothing but it. */
const DAEMON_SENTENCE = 'model aster-35b-a3b may not fit: it needs about 25794 MiB of VRAM and 23245 MiB are available to it';

/** The daemon's `preflight_warning` of `id`, `agoMs` before `at`, with its figures when it has them. */
function warning(at: number, id: number, agoMs: number, withFacts: boolean): Event {
  return {
    id,
    timestamp_ms: at - agoMs,
    kind: 'preflight_warning',
    severity: 'warn',
    message: DAEMON_SENTENCE,
    model: 'aster-35b-a3b',
    pid: null,
    duration_ms: null,
    ...(withFacts ? { preflight_facts: facts() } : {}),
  };
}

/**
 * The scenario's dashboard with three of the daemon's newest events: a warning that carries its
 * figures, one that carries none (an older daemon), and the start they are about. `at` is the
 * scenario's own clock, so the rows are the newest of the card.
 */
async function sample(): Promise<{ dashboard: Dashboard; at: number }> {
  const scenario = await loadScenario('ready');
  if (scenario.dashboard === null) throw new Error('no dashboard');
  const at = scenario.dashboard.sampled_at_ms ?? 0;
  const dashboard: Dashboard = {
    ...scenario.dashboard,
    events: {
      events: [
        ...(scenario.dashboard.events?.events ?? []),
        warning(at, 901, 60_000, true),
        warning(at, 900, 45_000, false),
        { id: 902, timestamp_ms: at - 20_000, kind: 'model_started', severity: 'info', message: 'started model=aster-35b-a3b preset=balanced', model: 'aster-35b-a3b', pid: 4242, duration_ms: 12_773 },
      ],
    },
  };
  return { dashboard, at };
}

const EN_SENTENCE = 'The memory check before the start measured: Aster 35B-A3B needs about 24.6 GB of GPU memory. 22.7 GB are free for it.';
const DE_SENTENCE = 'Die Speicherprüfung vor dem Start hat gemessen: Aster 35B-A3B braucht etwa 24,6 GB GPU-Speicher. Frei sind 22,7 GB.';

describe('the memory check row of the events list', () => {
  it('words the figures in English when the event carries them', async () => {
    const rows = eventRows((await sample()).dashboard, en);
    const row = rows.find((entry) => entry.id === 901);
    expect(row).toMatchObject({ severity: 'warn', title: 'Memory check', crash: false });
    expect(plain(row?.detail ?? '')).toBe(EN_SENTENCE);
  });

  it("words the figures in German, the modal's sentence and not the daemon's English", async () => {
    const rows = eventRows((await sample()).dashboard, de);
    const row = rows.find((entry) => entry.id === 901);
    expect(row).toMatchObject({ severity: 'warn', title: 'Speicherprüfung' });
    expect(plain(row?.detail ?? '')).toBe(DE_SENTENCE);
  });

  it("keeps the daemon's sentence for an event of an older daemon, in both languages", async () => {
    for (const i18n of [en, de]) {
      const rows = eventRows((await sample()).dashboard, i18n);
      expect(rows.find((entry) => entry.id === 900)?.detail).toBe(DAEMON_SENTENCE);
    }
  });

  it('says what the events card says, on the start page\'s Recent card', async () => {
    const { dashboard, at } = await sample();
    const warned = recentEvents(dashboard, at, de).find((item) => item.id === 901);
    expect(warned?.title).toBe('Speicherprüfung');
    expect(plain(warned?.detail ?? '')).toBe(DE_SENTENCE);
    const old = recentEvents(dashboard, at, en).find((item) => item.id === 900);
    expect(old?.detail).toBe(DAEMON_SENTENCE);
  });

  it('reads an unreadable object as absent, and never fails the parse over it', () => {
    const at = Date.UTC(2026, 9, 31, 14, 30);
    const row = (id: number, preflightFacts: unknown): Record<string, unknown> => ({
      id,
      timestamp_ms: at,
      kind: 'preflight_warning',
      severity: 'warn',
      message: "the daemon's sentence",
      model: 'aster-35b-a3b',
      pid: null,
      duration_ms: null,
      ...(preflightFacts === undefined ? {} : { preflight_facts: preflightFacts }),
    });
    const parsed = EventsSchema.parse({
      events: [row(1, 'a string, not an object'), row(2, { model: '', estimate_mib: 'a lot' }), row(3, null), row(4, undefined), row(5, facts())],
    });
    expect(parsed.events.map((event) => event.preflight_facts)).toEqual([null, null, null, undefined, facts()]);
  });
});
