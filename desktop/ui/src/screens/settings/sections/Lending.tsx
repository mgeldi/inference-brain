// GPU lending: who holds the GPU now (read from the daemon's status), and the two choices no
// setting keeps yet, an allow-list and a longest loan. They are shown, off, with the reason.
import { useAppState } from '../../../app/AppContext';
import { StateGlyph } from '../../../components/state/StateGlyph';
import { Button } from '../../../components/ui/Button';
import { useI18n } from '../../../i18n/react';
import { MIDDLE_DOT, SPACE } from '../../../lib/symbols';
import { SetRow, SetSection } from '../layout';

export const LENDING_ID = 'lease';

function reasonLine(reason: string): string {
  return `${MIDDLE_DOT}${SPACE}${reason}`;
}

function Holders() {
  const { t, format } = useI18n();
  const holders = useAppState((state) => state.dashboard?.status.lease.holders ?? null);
  // `since_ms` is when the loan began (epoch ms): the row says how long ago, as Home and Activity do.
  const nowMs = useAppState((state) => state.dashboard?.sampled_at_ms ?? null) ?? Date.now();
  if (holders === null) return <span className="text-fg-3">{t('settings.common.unknown')}</span>;
  if (holders.length === 0) return <span className="text-fg-3">{t('settings.lending.none')}</span>;
  return (
    <ul className="m-0 grid w-full list-none gap-0 overflow-hidden rounded-lg border border-line p-0">
      {holders.map((holder) => (
        <li key={holder.id} className="flex h-10 items-center gap-2.5 border-t border-line pr-3 pl-3 first:border-t-0">
          <StateGlyph name="lent" size={16} />
          <span className="min-w-0 truncate font-medium">{holder.holder}</span>
          {holder.reason === null || holder.reason === '' ? null : (
            <span className="min-w-0 truncate text-xs text-fg-3">{reasonLine(holder.reason)}</span>
          )}
          <span className="ml-auto text-xs whitespace-nowrap text-fg-3 tabular-nums">
            {t('settings.lending.since', { time: format.duration(Math.max(0, nowMs - holder.since_ms)) })}
          </span>
        </li>
      ))}
    </ul>
  );
}

export function Lending() {
  const { t } = useI18n();
  return (
    <SetSection id={LENDING_ID} title={t('settings.lending.title')}>
      <SetRow id="lending-now" label={t('settings.lending.now')} description={t('settings.lending.nowHint')} stack>
        <Holders />
      </SetRow>
      <SetRow
        id="lending-allowed"
        label={t('settings.lending.allowed')}
        description={t('settings.lending.allowedHint')}
        reason={t('settings.lending.allowedWhy')}
      >
        <Button size="sm" disabled>
          {t('settings.lending.allow')}
        </Button>
      </SetRow>
    </SetSection>
  );
}
