// The speed card of an engine that reports no request figures (T-094): the reason it declares, in
// its own words, and what the gateway counted itself. Never a bare "no requests": the person is told
// why there is no speed and still sees how busy the model is.
import { ChevronRight } from 'lucide-react';
import { Link } from 'react-router';

import { CounterRow } from '../../components/domain/CounterRow';
import { ReasonBlock } from '../../components/domain/ReasonBlock';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { ENGINES } from '../../app/routes';
import { useI18n } from '../../i18n/react';

/** What the public port counted of the requests it passed to the model (`request_telemetry.gateway`). */
export interface GatewayCounts {
  readonly inFlight: number;
  readonly waiting: number;
  readonly lastMinute: number;
  readonly lastHour: number;
  readonly failed: number;
}

interface GapCardProps {
  /** The engine's declared reason, as the daemon words it. */
  readonly reason: string;
  readonly counts: GatewayCounts;
}

/** The card. */
export function GapCard({ reason, counts }: GapCardProps) {
  const { t, format } = useI18n();
  const body = [reason, t('home.gap.body')].filter((part) => part !== '').join(' ');
  return (
    <Card aria-labelledby="home-speed">
      <CardHeader
        level={2}
        title={
          <span id="home-speed">
            {t('home.speed.title')} <span className="text-xs font-normal text-fg-3">{t('home.speed.aside')}</span>
          </span>
        }
        meta={t('home.gap.counted')}
      />
      <CardBody>
        <ReasonBlock title={t('home.gap.title')}>{body}</ReasonBlock>
        <CounterRow
          className="mt-4"
          counters={[
            { label: t('home.gap.inFlight'), value: format.number(counts.inFlight) },
            { label: t('home.gap.waiting'), value: format.number(counts.waiting) },
            { label: t('home.gap.lastMinute'), value: format.number(counts.lastMinute) },
            { label: t('home.gap.lastHour'), value: format.number(counts.lastHour) },
            { label: t('home.gap.failed'), value: format.number(counts.failed) },
          ]}
        />
        <p className="m-0 mt-4 flex justify-end text-xs">
          <Link to={ENGINES.path} className="inline-flex items-center gap-1 rounded-sm font-medium text-fg-2 hover:text-fg">
            {t('home.gap.why')}
            <Icon icon={ChevronRight} size={12} />
          </Link>
        </p>
      </CardBody>
    </Card>
  );
}
