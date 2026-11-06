// The "Recent" card: what the model and the card did lately, newest first, from the daemon's events.
import { Link } from 'react-router';

import { EventMark } from '../../components/state/EventMark';
import { Card, CardHeader } from '../../components/ui/Card';
import { ACTIVITY } from '../../app/routes';
import { useI18n } from '../../i18n/react';
import type { RecentItem } from './recent';

interface RecentCardProps {
  readonly items: readonly RecentItem[];
  /** The daemon's clock at the sample, as the time of each row is counted back from it. */
  readonly nowMs: number;
}

/** The card. */
export function RecentCard({ items, nowMs }: RecentCardProps) {
  const { t, format } = useI18n();
  return (
    <Card aria-labelledby="home-recent" className="overflow-hidden">
      <CardHeader
        level={2}
        title={<span id="home-recent">{t('home.recent.title')}</span>}
        meta={
          <Link to={ACTIVITY.path} className="rounded-sm font-medium text-fg-2 hover:text-fg">
            {t('home.recent.all')}
          </Link>
        }
      />
      {items.length === 0 ? (
        <p className="m-0 p-4 text-fg-3">{t('home.recent.empty')}</p>
      ) : (
        <ul className="m-0 list-none p-0">
          {items.map((item) => (
            <li key={item.id} data-recent-icon={item.glyph} className="grid grid-cols-[16px_minmax(0,1fr)_auto] items-start gap-2.5 border-t border-line px-4 py-2.5 first:border-t-0">
              <EventMark icon={item.glyph} />
              <div className="min-w-0">
                <div className="[overflow-wrap:anywhere]">{item.title}</div>
                {item.detail === null ? null : <div className="text-xs leading-[18px] text-fg-3 [overflow-wrap:anywhere]">{item.detail}</div>}
              </div>
              <time dateTime={new Date(nowMs - item.ageMs).toISOString()} className="text-xs leading-5 whitespace-nowrap text-fg-3 tabular-nums">
                {format.ago(item.ageMs)}
              </time>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}
