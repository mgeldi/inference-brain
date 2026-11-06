// The gateway card: what the public port counted, as counted, never estimated. The first rows come
// from the status every daemon gives (requests in progress, started in the last minute and hour,
// failed); the rest (open connections, requests turned away by reason, model switches, wake-ups, the
// largest request) come from the optional counters read, and a row the daemon does not count is not
// drawn at all rather than shown as a zero.
import { Info } from 'lucide-react';

import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';
import type { GatewayCounters } from '../../api/activity';
import { rejectionWords, type GatewayFacts } from './gateway';

interface GatewayCardProps {
  readonly facts: GatewayFacts;
  readonly counters: GatewayCounters | null;
  /** Whether the daemon has a counters read at all (the note under the rows says what is not counted). */
  readonly countersSupported: boolean;
}

function Row({ label, value, sub = false }: { readonly label: string; readonly value: string; readonly sub?: boolean }) {
  return (
    <>
      <dt className={sub ? 'pl-3 text-xs text-fg-3' : 'text-fg-2'}>{label}</dt>
      <dd className={sub ? 'm-0 text-right text-xs text-fg-3 tabular-nums' : 'm-0 text-right tabular-nums'}>{value}</dd>
    </>
  );
}

/** The card. */
export function GatewayCard({ facts, counters, countersSupported }: GatewayCardProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const rejected = counters?.rejected ?? null;
  const rejectedTotal = rejected === null ? null : rejected.reasons.reduce((sum, entry) => sum + entry.count, 0);
  return (
    <Card aria-labelledby="activity-gateway">
      <CardHeader level={2} title={<span id="activity-gateway">{t('activity.gateway.title')}</span>} meta={t('activity.gateway.meta')} />
      <CardBody>
        <dl className="m-0 grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 gap-y-2.5 text-sm">
          <Row label={t('activity.gateway.inFlight')} value={format.number(facts.inFlight)} />
          {counters?.connections == null ? null : <Row label={t('activity.gateway.connections')} value={format.number(counters.connections)} />}
          <Row label={t('activity.gateway.lastMinute')} value={format.number(facts.lastMinute)} />
          <Row label={t('activity.gateway.lastHour')} value={format.number(facts.lastHour)} />
          <Row label={t('activity.gateway.failed')} value={format.number(facts.failed)} />
          {rejectedTotal === null || rejected === null ? null : (
            <>
              <Row label={t('activity.gateway.rejected')} value={format.number(rejectedTotal)} />
              {rejected.reasons.map((entry) => (
                <Row key={entry.reason} sub label={rejectionWords(entry.reason, i18n)} value={format.number(entry.count)} />
              ))}
            </>
          )}
          {counters?.switches == null ? null : <Row label={t('activity.gateway.switches')} value={format.number(counters.switches)} />}
          {counters?.wakeups == null ? null : <Row label={t('activity.gateway.wakeups')} value={format.number(counters.wakeups)} />}
          {counters?.largest_request_bytes == null ? null : (
            <Row label={t('activity.gateway.largest')} value={format.bytes(counters.largest_request_bytes)} />
          )}
        </dl>
        {countersSupported ? null : (
          <p className="m-0 mt-4 flex gap-2 text-xs text-fg-3">
            <Icon icon={Info} size={14} className="mt-0.5" />
            {t('activity.gateway.uncounted')}
          </p>
        )}
      </CardBody>
    </Card>
  );
}
