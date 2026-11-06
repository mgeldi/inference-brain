// "Switch rules": the three limits of the routed switch, read-only, with the link to where they are
// changed, and the day's switches when the daemon counts them. The limits are catalog settings the
// Settings screen edits; this card shows what the catalog says (or the default it falls back to).
import type { ReactNode } from 'react';
import { Link } from 'react-router';

import type { RoleUsage } from '../../api/roleUsage';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { SETTINGS } from '../../app/routes';
import { useI18n } from '../../i18n/react';
import { lastSwitchLine } from './words';

/** The three limits as the catalog states them (or the defaults it falls back to). */
export interface Rules {
  /** Seconds a freshly ready model is held; `0` is no dwell. */
  readonly dwellSeconds: number;
  /** Switches that may start in a minute; `0` is no limit. */
  readonly perMinute: number;
  /** The conversation memory is saved when the model is switched. */
  readonly saveMemory: boolean;
}

interface RulesCardProps {
  readonly rules: Rules;
  /** The Gateway section of Settings is where the limits are changed, and it shows in Expert detail. */
  readonly expert: boolean;
  /** The day's switches; `null` when the daemon cannot say. */
  readonly usage: RoleUsage | null;
  /** The daemon has a document for the day's figures (they may not have come yet). */
  readonly known: boolean;
}

function Facts({ children }: { readonly children: ReactNode }) {
  return <dl className="m-0 grid grid-cols-[minmax(0,1fr)_auto] gap-x-4 gap-y-2 text-sm">{children}</dl>;
}

function Fact({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <>
      <dt className="text-fg-2">{label}</dt>
      <dd className="m-0 text-right tabular-nums">{children}</dd>
    </>
  );
}

export function RulesCard({ rules, expert, usage, known }: RulesCardProps) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const last = usage?.switches.last ?? null;
  return (
    <Card aria-labelledby="roles-rules-title">
      <CardHeader
        level={2}
        title={<span id="roles-rules-title">{t('roles.rules.title')}</span>}
        meta={
          <Link to={SETTINGS.path} aria-label={t('roles.rules.changeLabel')} className="rounded-sm font-medium text-fg-2 hover:text-fg">
            {t('roles.rules.change')}
          </Link>
        }
      />
      <CardBody className="grid gap-4">
        <Facts>
          <Fact label={t('roles.rules.dwell')}>{rules.dwellSeconds === 0 ? t('roles.rules.none') : t('roles.rules.seconds', { count: format.number(rules.dwellSeconds) })}</Fact>
          <Fact label={t('roles.rules.perMinute')}>{rules.perMinute === 0 ? t('roles.rules.none') : format.number(rules.perMinute)}</Fact>
          <Fact label={t('roles.rules.saveMemory')}>{rules.saveMemory ? t('roles.rules.yes') : t('roles.rules.no')}</Fact>
        </Facts>
        {expert ? null : <Note>{t('roles.rules.expertHint')}</Note>}
        <div className="h-px bg-line" aria-hidden="true" />
        {usage === null ? (
          known ? null : <Note>{t('roles.rules.notCounted')}</Note>
        ) : (
          <Facts>
            <Fact label={t('roles.rules.today')}>{format.number(usage.switches.today)}</Fact>
            {last === null ? null : (
              <Fact label={t('roles.rules.last')}>
                {lastSwitchLine(last, i18n)}
              </Fact>
            )}
            <Fact label={t('roles.rules.refused')}>{format.number(usage.switches.refused)}</Fact>
          </Facts>
        )}
      </CardBody>
    </Card>
  );
}
