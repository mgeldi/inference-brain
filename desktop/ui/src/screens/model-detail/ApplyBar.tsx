// The bar under the page: what applying would do, in one line, and the two buttons. It is the one
// place the page says what a restart costs, and where a refusal's words land (in a status line that
// is read out). Blocked, the line becomes the reason and the primary button is off.
import { StateGlyph } from '../../components/state/StateGlyph';
import { Button } from '../../components/ui/Button';
import { useI18n } from '../../i18n/react';
import type { BarWords } from './bar';

interface ApplyBarProps {
  readonly bar: BarWords;
  readonly dirty: boolean;
  readonly canApply: boolean;
  readonly onDiscard: () => void;
  readonly onApply: () => void;
}

export function ApplyBar({ bar, dirty, canApply, onDiscard, onApply }: ApplyBarProps) {
  const { t } = useI18n();
  const busy = bar.applyLabel === 'saving' || bar.applyLabel === 'restarting';
  return (
    <div id="md-bar" role="region" aria-label={t('modelDetail.bar.label')} className="sticky bottom-0 z-(--ib-z-sticky) border-t border-line bg-panel">
      <div className="ib-page-frame flex w-full flex-wrap items-center gap-x-2.5 gap-y-2 py-3">
        <p
          role={bar.tone === 'failed' ? 'alert' : 'status'}
          className="m-0 flex min-w-0 flex-1 basis-[280px] flex-wrap items-center gap-x-2 gap-y-0.5 text-fg-2"
        >
          {bar.glyph === null ? null : <StateGlyph name={bar.glyph} />}
          {bar.lead === '' ? null : <b className="min-w-0 font-medium text-fg">{bar.lead}</b>}
          {bar.lead === '' || bar.rest === '' ? null : <span aria-hidden="true" className="size-[3px] flex-none rounded-full bg-fg-3" />}
          {bar.rest === '' ? null : <span className="min-w-0">{bar.rest}</span>}
        </p>
        <div className="ml-auto flex flex-none items-center gap-1.5">
          {dirty ? (
            <Button variant="ghost" disabled={busy} onClick={onDiscard}>
              {t('modelDetail.bar.discard')}
            </Button>
          ) : null}
          <Button variant="primary" busy={busy} disabled={!canApply} onClick={onApply}>
            {t(`modelDetail.bar.${bar.applyLabel}`)}
          </Button>
        </div>
      </div>
    </div>
  );
}
