// The progress card of the one-button setup: three rows, the engine, the model and the start, each with
// the glyph of its state, its name and its words. A row that runs a download adds the bar with the
// percent and the size in its words, and under it the rate and the time left the window works out from
// the byte counts it saw (`transfer.ts`), once it has seen a few seconds of them; a row
// that failed says what failed in one sentence and keeps the job's own words under it in `fg-3`.
import { StateGlyph } from '../../components/state/StateGlyph';
import { Card } from '../../components/ui/Card';
import { Progress } from '../../components/ui/Progress';
import { useI18n } from '../../i18n/react';
import { cn } from '../../lib/cn';
import type { PartRow } from './setupJob';

/** The rows of a setup, as `rowsOf` words them. */
export function SetupProgressCard({ rows }: { readonly rows: readonly PartRow[] }) {
  const { t } = useI18n();
  return (
    <Card aria-label={t('wizard.recommend.progress.group')}>
      {/* the parts as they change, said once; the byte counters are not a live region (the bar has its own value) */}
      <p role="status" className="sr-only">
        {/* a part that already ends a sentence ("… in den Logs.") is not given a second period */}
        {rows.map((row) => `${row.name}: ${row.announce.replace(/\.$/, '')}`).join('. ')}
      </p>
      <ul className="m-0 list-none p-0">
        {rows.map((row) => (
          <li
            key={row.part}
            data-part={row.part}
            data-state={row.state}
            className="grid grid-cols-[16px_72px_minmax(0,1fr)] items-start gap-x-3 gap-y-1.5 border-t border-line px-4 py-3.5 first:border-t-0"
          >
            <StateGlyph name={row.glyph} className="mt-[3px]" {...(row.percent === null ? {} : { progress: row.percent })} />
            <b className={cn('font-medium', row.state === 'waiting' && 'text-fg-2')}>{row.name}</b>
            <div className="min-w-0">
              <span className={cn('[overflow-wrap:anywhere]', row.state === 'failed' ? 'text-bad-fg' : row.state === 'waiting' ? 'text-fg-2' : undefined)}>{row.status}</span>
              {row.percent === null ? null : <Progress className="mt-2" value={row.percent} label={`${row.name}: ${row.status}`} />}
              {row.pace === null ? null : (
                <p data-slot="setup-pace" className="m-0 mt-1 text-xs text-fg-3 tabular-nums">
                  {row.pace}
                </p>
              )}
              {row.words === null ? null : <p className="m-0 mt-1 text-xs text-fg-3 [overflow-wrap:anywhere]">{row.words}</p>}
            </div>
          </li>
        ))}
      </ul>
    </Card>
  );
}
