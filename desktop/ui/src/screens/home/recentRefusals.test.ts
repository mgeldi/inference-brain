import { describe, expect, it } from 'vitest';

import { loadScenario } from '../../api/fixtureData';
import type { Dashboard } from '../../api';
import { createI18n } from '../../i18n';
import { recentEvents } from './recent';

// The Recent list words a refusal of the public port and the power-profile notices itself: the
// daemon's sentences are for the logs and carry rule numbers and catalog keys.

async function dashboardWith(kind: string, severity: 'info' | 'warn' | 'error', message: string): Promise<Dashboard> {
  const { dashboard } = await loadScenario('ready');
  if (dashboard === null) throw new Error('no dashboard');
  const at = (dashboard.sampled_at_ms ?? 0) - 500;
  return { ...dashboard, events: { events: [{ id: 900, timestamp_ms: at, kind, severity, message, pid: null, duration_ms: null, model: null }] } };
}

const JARGON = ['R-8', 'R-M3', 'gateway_auth', 'bearer', 'token', 'keyring', 'D-Bus', 'PPD', 'cookie'];

describe('the recent list on a refusal of the port', () => {
  it('says an app was turned away because it sent no valid key', async () => {
    const dashboard = await dashboardWith('gateway_auth_rejected', 'warn', 'refused a request from 127.0.0.1 to public inference port 8081: no valid bearer token (gateway_auth = token, R-8)');

    const [item] = recentEvents(dashboard, dashboard.sampled_at_ms ?? 0, createI18n('en'));

    expect(item).toMatchObject({ glyph: 'warn', title: 'An app was turned away: it sent no valid key', detail: null });
    for (const jargon of JARGON) expect(item?.title).not.toContain(jargon);
  });

  it('says it in German as well', async () => {
    const dashboard = await dashboardWith('gateway_auth_rejected', 'warn', 'anything');

    const [item] = recentEvents(dashboard, dashboard.sampled_at_ms ?? 0, createI18n('de'));

    expect(item?.title).toBe('Eine App wurde abgewiesen: kein gültiger Schlüssel');
  });

  it.each([
    ['gateway_host_forbidden', 'A request was turned away: unknown address'],
    ['gateway_token_unavailable', 'Requests are turned away: no key in the system key store'],
  ])('words %s', async (kind, title) => {
    const dashboard = await dashboardWith(kind, 'warn', 'the Host or Origin names no address of this port (DNS-rebinding rule, R-M3-39)');

    const [item] = recentEvents(dashboard, dashboard.sampled_at_ms ?? 0, createI18n('en'));

    expect(item?.title).toBe(title);
  });
});

describe('the recent list on the power profile', () => {
  it('says the PC is not on its performance profile, without the system\'s own text', async () => {
    const dashboard = await dashboardWith('host_performance_lost', 'warn', 'D-Bus handshake failed: EXTERNAL rejected by the server');

    const [item] = recentEvents(dashboard, dashboard.sampled_at_ms ?? 0, createI18n('en'));

    expect(item).toMatchObject({ glyph: 'warn', title: 'The PC is not on its performance power profile' });
    for (const jargon of JARGON) expect(item?.title).not.toContain(jargon);
  });

  it('says it is back', async () => {
    const dashboard = await dashboardWith('host_performance_restored', 'info', 'This PC is back on its performance power profile.');

    const [item] = recentEvents(dashboard, dashboard.sampled_at_ms ?? 0, createI18n('de'));

    expect(item).toMatchObject({ glyph: 'ready', title: 'Der PC ist wieder im Leistungsprofil' });
  });
});
