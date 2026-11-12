// The "Requests" card: one row per endpoint with what runs, what waits, how many it served since the
// service started and how fast it answers. The counts are the gateway's own, so they are right with
// no engine data; an endpoint whose engine reports no speed says "not reported" and why (T-094),
// and a count nobody has read is a dash, never a zero.
import { Info } from 'lucide-react';

import { StateGlyph } from '../../components/state/StateGlyph';
import { Card, CardHeader } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { Cell, Columns, HeadCell, Row, Table } from '../../components/ui/Table';
import { useI18n } from '../../i18n/react';
import { EN_DASH, MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { engineLabel } from '../engines/words';
import { gapReason } from '../home/gapReason';
import type { EndpointRow } from './endpoints';
import type { GatewayCounters } from '../../api/activity';

interface EndpointsCardProps {
  readonly rows: readonly EndpointRow[];
  /** The counters read, when the daemon has one: the by-role line and the sidecar's counts come from it. */
  readonly counters: GatewayCounters | null;
}

function Count({ value }: { readonly value: number | null }) {
  const { format } = useI18n();
  return <>{value === null ? EN_DASH : format.number(value)}</>;
}

function Name({ row }: { readonly row: EndpointRow }) {
  const i18n = useI18n();
  const { t } = i18n;
  const facts = [row.model, row.engine === null ? null : engineLabel(i18n, row.engine)].filter((part): part is string => part !== null && part !== '');
  return (
    <div className="grid grid-cols-[16px_minmax(0,1fr)] items-start gap-x-2.5">
      <StateGlyph name={row.glyph} className="mt-0.5" />
      <div className="min-w-0">
        <b className="font-medium">
          {t(row.role === 'main' ? 'activity.requests.main' : row.role === 'sidecar' ? 'activity.requests.sidecar' : 'activity.requests.other')}
          {row.port === null ? null : (
            <span className="ml-1.5 font-mono text-code font-normal text-fg-3 tabular-nums">
              {t('activity.requests.port', { port: row.port })}
            </span>
          )}
        </b>
        {facts.length === 0 ? null : (
          <div className="text-xs leading-[18px] text-fg-3 [overflow-wrap:anywhere]">
            {facts.join(`${SPACE}${MIDDLE_DOT}${SPACE}`)}
          </div>
        )}
      </div>
    </div>
  );
}

function Speed({ row }: { readonly row: EndpointRow }) {
  const { t, format } = useI18n();
  if (row.speed.kind === 'value') {
    return <>{t('activity.requests.speedValue', { speed: format.number(row.speed.perSecond, 0) })}</>;
  }
  if (row.speed.kind === 'gap') return <span className="text-fg-3">{t('activity.requests.notReported')}</span>;
  return <>{EN_DASH}</>;
}

/** The card. */
export function EndpointsCard({ rows, counters }: EndpointsCardProps) {
  const { t, format } = useI18n();
  const i18n = useI18n();
  const uncounted = rows.some((row) => row.role === 'sidecar' && row.total === null);
  return (
    <Card aria-labelledby="activity-requests" className="overflow-hidden">
      <CardHeader level={2} title={<span id="activity-requests">{t('activity.requests.title')}</span>} meta={t('activity.requests.meta')} />
      {rows.length === 0 ? (
        <p className="m-0 p-4 text-fg-3">{t('activity.requests.empty')}</p>
      ) : (
        <Table>
          <Columns widths={[undefined, '60px', '68px', '84px', '124px']} />
          <thead>
            <tr>
              <HeadCell>{t('activity.requests.endpoint')}</HeadCell>
              <HeadCell align="right">{t('activity.requests.running')}</HeadCell>
              <HeadCell align="right">{t('activity.requests.waiting')}</HeadCell>
              <HeadCell align="right">{t('activity.requests.total')}</HeadCell>
              <HeadCell align="right">{t('activity.requests.speed')}</HeadCell>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <EndpointRows key={row.id} row={row} reason={row.speed.kind === 'gap' ? gapReason(row.speed.code, row.speed.reason, i18n) : null} />
            ))}
          </tbody>
        </Table>
      )}
      {uncounted ? (
        <p className="m-0 flex gap-2 border-t border-line px-4 py-3 text-xs text-fg-3">
          <Icon icon={Info} size={14} className="mt-0.5" />
          {t('activity.requests.uncounted')}
        </p>
      ) : null}
      {counters !== null && counters.roles.length > 0 ? (
        <p className="m-0 border-t border-line bg-panel px-4 py-2.5 text-xs text-fg-2">
          {t('activity.requests.byRole')}
          {counters.roles.map((entry) => (
            <span key={entry.role} className="ml-2 inline-flex gap-1">
              <code className="font-mono text-code">{entry.role}</code>
              <span className="tabular-nums">{format.number(entry.count)}</span>
            </span>
          ))}
        </p>
      ) : null}
    </Card>
  );
}

function EndpointRows({ row, reason }: { readonly row: EndpointRow; readonly reason: string | null }) {
  const { t } = useI18n();
  // A row that has its reason under it shares one frame with it: no hairline between them.
  const flush = reason === null ? '' : 'border-b-0!';
  return (
    <>
      <Row data-endpoint={row.id} className="h-auto min-h-14 hover:bg-transparent!">
        <Cell className={flush + ' py-2.5'}>
          <Name row={row} />
        </Cell>
        <Cell align="right" numeric className={flush}>
          <Count value={row.running} />
        </Cell>
        <Cell align="right" numeric className={flush}>
          <Count value={row.waiting} />
        </Cell>
        <Cell align="right" numeric className={flush}>
          <Count value={row.total} />
        </Cell>
        <Cell align="right" numeric className={flush}>
          <Speed row={row} />
        </Cell>
      </Row>
      {reason === null ? null : (
        <tr data-why={row.id}>
          <td colSpan={5} className="border-b border-line px-4 pt-0 pb-3 group-last/row:border-b-0">
            <p className="m-0 ml-[26px] flex gap-2 text-xs leading-[18px] text-fg-3">
              <Icon icon={Info} size={14} className="mt-0.5" />
              <span>
                <b className="font-medium text-fg-2">{reason}</b> {t('activity.requests.why')}
              </span>
            </p>
          </td>
        </tr>
      )}
    </>
  );
}
