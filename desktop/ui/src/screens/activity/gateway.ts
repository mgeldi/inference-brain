// The gateway card's figures from what every daemon reports (`request_telemetry.gateway` and the
// hibernation queue), and the words for the reasons the gateway turns a request away. Pure.
import type { Dashboard } from '../../api';
import type { I18n, MessageKey } from '../../i18n';

export interface GatewayFacts {
  readonly inFlight: number;
  readonly lastMinute: number;
  readonly lastHour: number;
  readonly failed: number;
}

/** What the public port counted since the service started, from the dashboard. */
export function gatewayFacts(dashboard: Dashboard): GatewayFacts {
  const gateway = dashboard.status.request_telemetry.gateway;
  return { inFlight: gateway.in_flight, lastMinute: gateway.started_1m, lastHour: gateway.started_1h, failed: gateway.failed };
}

/** The reasons this build has words for, by the daemon's stable word. */
export const REJECTION_WORDS: Readonly<Record<string, MessageKey>> = {
  switch_dwell: 'activity.gateway.reasonDwell',
  switch_rate_limited: 'activity.gateway.reasonRate',
  switch_backoff: 'activity.gateway.reasonBackoff',
  gpu_lease_active: 'activity.gateway.reasonLease',
};

/** The words of a rejection reason; a word this build does not know is shown as the daemon wrote it. */
export function rejectionWords(reason: string, i18n: I18n): string {
  const key = REJECTION_WORDS[reason];
  return key === undefined ? reason : i18n.dynamic(key);
}
