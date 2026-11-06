// "Check configuration": the product service's preflight, run when the person asks and shown as the
// doctor's own lines, each with its status word and marked as its words (`settings.diagnostics.check.said`).
// A check that finds something is a failed job, but its report is the answer, so the rows are read from
// the snapshot's report and not from the job's words. The strict check names every model it found a
// fault in: the report carries each finding as a row with the reason's stable **code**, and the window
// words that code in its own language (`doctor.ts`, `reasonWords.ts`, PL1) — the file the reason names
// stands below it in mono. A report of an older shell carries no codes: the page reads the verdict's
// text as one row per model and shows the check's own sentence, marked as its words. Nothing runs
// until a button is pressed.
//
// D2: a model whose **file** is missing is a problem the archive answers — the card stays as a
// reference and the check stops naming it. So each such row gets "Archive", which opens the same
// dialog the card on the Models screen opens (the plan, the kept files, the origin), and the count
// line gets "Archive all N": the one write of `ArchiveModels` that deletes nothing, because the files
// are already gone. A row whose engine is missing keeps its file, so it is never in the bulk archive
// and gets no entry here; the card's own dialog of one archive is the way to it.
import { useMemo, useState } from 'react';

import { useAppState, useStore } from '../../../app/AppContext';
import { liveStateOf } from '../../../app/liveState';
import { StateGlyph } from '../../../components/state/StateGlyph';
import { Button } from '../../../components/ui/Button';
import { FieldMessage } from '../../../components/ui/Field';
import { useI18n } from '../../../i18n/react';
import { cn } from '../../../lib/cn';
import { archiveAllAction } from '../../models/archive';
import { ArchiveDialog } from '../../models/ArchiveDialog';
import { buildItems, type ModelItem } from '../../models/items';
import { fallbackKeyOf, useArchiveModel } from '../../models/useArchiveModel';
import { archivableIssue, checkAction, extraOf, issuesOf, lastCheck, rememberCheck, reportAfter, rowsOf, type Remembered } from '../doctor';
import { SetRow } from '../layout';
import { reasonWords } from '../reasonWords';
import { useRunAction } from '../useAction';
import { BulkArchiveDialog } from './BulkArchiveDialog';

/** The strict check reads every model's files: it may take longer than a setting's write. */
const CHECK_WAIT_MS = 180_000;

type Phase =
  | { readonly kind: 'idle' }
  | { readonly kind: 'working'; readonly strict: boolean }
  | { readonly kind: 'failed'; readonly message: string | null }
  | { readonly kind: 'done'; readonly check: Remembered };

export function ConfigurationCheck() {
  const i18n = useI18n();
  const { t, tn, format } = i18n;
  const run = useRunAction();
  const store = useStore();
  const doctor = useAppState((state) => state.product?.doctor ?? null);
  const models = useAppState((state) => state.product?.catalog.models ?? []);
  const dashboard = useAppState((state) => state.dashboard);
  const product = useAppState((state) => state.product);
  const connection = useAppState((state) => state.connection);
  const [phase, setPhase] = useState<Phase>(() => {
    const check = lastCheck();
    return check === null ? { kind: 'idle' } : { kind: 'done', check };
  });
  /** The bulk archive: the confirm dialog, and the write that is running. */
  const [bulk, setBulk] = useState(false);
  const [busy, setBusy] = useState(false);

  const items = useMemo(() => {
    if (dashboard === null) return [];
    const live = liveStateOf({ connection, dashboard, product });
    return buildItems({ dashboard, product, live });
  }, [dashboard, product, connection]);
  const rowOf = (key: string): ModelItem['row'] | undefined => dashboard?.models.models.find((row) => row.key === key);
  const fallbackKey = useMemo(() => fallbackKeyOf(product, dashboard?.models.models ?? []), [product, dashboard]);
  const archive = useArchiveModel(() => fallbackKey);

  const check = async (strict: boolean): Promise<void> => {
    setPhase({ kind: 'working', strict });
    const outcome = await run(checkAction(strict), CHECK_WAIT_MS);
    // The report was stored before the job ended, so the snapshot the job's end came with holds it.
    const report = reportAfter(outcome, store.getState().product?.doctor ?? null);
    if (report === null) {
      setPhase({ kind: 'failed', message: outcome.message });
      return;
    }
    const done: Remembered = { at: Date.now(), strict };
    rememberCheck(done);
    setPhase({ kind: 'done', check: done });
  };

  const archiveAll = async (keys: readonly string[]): Promise<void> => {
    setBusy(true);
    const outcome = await run(archiveAllAction(keys), CHECK_WAIT_MS);
    setBusy(false);
    if (!outcome.ok) {
      store.dispatch({
        kind: 'toast',
        toast: {
          kind: 'bad',
          title: 'settings.diagnostics.archiveAll.failed',
          description: outcome.message === null || outcome.message === '' ? 'settings.diagnostics.archiveAll.failedNone' : 'models.refused.reason',
          values: { reason: outcome.message ?? '' },
        },
      });
      return;
    }
    store.dispatch({ kind: 'toast', toast: { kind: 'good', title: 'settings.diagnostics.archiveAll.done', values: { count: keys.length } } });
    setBulk(false);
  };

  const working = phase.kind === 'working';
  const shown = phase.kind === 'done' && doctor !== null ? { report: doctor, check: phase.check } : null;
  const rows = shown === null ? [] : rowsOf(shown.report);
  const issues = shown === null ? [] : issuesOf(shown.report);
  const extra = shown === null ? '' : extraOf(shown.report);
  // The models the report names whose file is gone: the rows the bulk archive takes (D2).
  const kept = issues
    .map((issue) => rowOf(issue.model))
    .filter((row): row is ModelItem['row'] => row !== undefined && archivableIssue(row));
  // A model the strict check names is read out by the name the person sees on their list.
  const names = useMemo(
    () => new Map(models.map((row) => [row.key, row.display_name === '' ? row.key : row.display_name])),
    [models],
  );
  return (
    <SetRow id="diagnostics-check" label={t('settings.diagnostics.check.title')} description={t('settings.diagnostics.check.hint')} stack>
      <div className="grid w-full gap-3">
        <div className="flex flex-wrap items-center gap-3">
          <Button
            busy={working && !phase.strict}
            disabled={working}
            onClick={() => {
              void check(false);
            }}
          >
            {working && !phase.strict ? t('settings.diagnostics.check.working') : t('settings.diagnostics.check.run')}
          </Button>
          <Button
            busy={working && phase.strict}
            disabled={working}
            onClick={() => {
              void check(true);
            }}
          >
            {working && phase.strict ? t('settings.diagnostics.check.working') : t('settings.diagnostics.check.runStrict')}
          </Button>
        </div>
        {phase.kind === 'failed' ? (
          <FieldMessage tone="error">
            {phase.message === null || phase.message === ''
              ? t('settings.diagnostics.check.failedNone')
              : t('settings.diagnostics.check.failed', { reason: phase.message })}
          </FieldMessage>
        ) : null}
        {shown === null ? null : (
          <div className="grid gap-2" role="status">
            <span className="text-xs text-fg-3">
              {t(shown.check.strict ? 'settings.diagnostics.check.lastStrict' : 'settings.diagnostics.check.last', { time: format.clock(shown.check.at) })}
            </span>
            {issues.length === 0 ? null : (
              <span className="flex flex-wrap items-center gap-3 text-sm font-medium" data-need-fix>
                <span>{tn('settings.diagnostics.check.needFix', issues.length, { total: models.length })}</span>
                {kept.length === 0 ? null : (
                  <Button
                    size="sm"
                    disabled={busy}
                    onClick={() => {
                      setBulk(true);
                    }}
                  >
                    {t('settings.diagnostics.check.archiveAll', { count: kept.length })}
                  </Button>
                )}
              </span>
            )}
            <ul aria-label={t('settings.diagnostics.check.resultLabel')} className="m-0 grid max-w-[72ch] list-none p-0">
              {issues.length === 0
                ? rows.map((row, index) => (
                    <li
                      key={`${String(index)}-${row.name}`}
                      data-status={row.status}
                      className="grid grid-cols-[16px_minmax(0,1fr)] gap-x-2.5 gap-y-0.5 border-t border-line py-2.5 first:border-t-0 first:pt-0 last:pb-0"
                    >
                      <StateGlyph name={row.status === 'pass' ? 'ready' : 'failed'} className="mt-0.5" />
                      <div className="grid min-w-0 gap-0.5">
                        <span className="flex flex-wrap items-baseline gap-x-2">
                          <b className={cn('font-medium', row.status === 'pass' ? 'text-good-fg' : 'text-bad-fg')}>
                            {t(row.status === 'pass' ? 'settings.diagnostics.check.ok' : 'settings.diagnostics.check.fix')}
                          </b>
                          <span className="font-medium">{row.name}</span>
                        </span>
                        {row.detail === '' ? null : (
                          <span className="text-xs leading-[18px] break-words whitespace-pre-wrap text-fg-3">
                            {t('settings.diagnostics.check.said', { sentence: row.detail })}
                          </span>
                        )}
                      </div>
                    </li>
                  ))
                : issues.map((issue, index) => (
                    <li
                      key={`${issue.model}-${String(index)}`}
                      data-status="fix"
                      data-model={issue.model}
                      className="grid grid-cols-[16px_minmax(0,1fr)] gap-x-2.5 gap-y-0.5 border-t border-line py-2.5 first:border-t-0 first:pt-0 last:pb-0"
                    >
                      <StateGlyph name="failed" className="mt-0.5" />
                      <div className="grid min-w-0 gap-0.5">
                        <b className="font-medium text-bad-fg">{names.get(issue.model) ?? issue.model}</b>
                        <span className="text-xs leading-[18px] break-words whitespace-pre-wrap text-fg-3">{reasonWords(i18n, issue)}</span>
                        {issue.path === null ? null : (
                          <code className="truncate font-mono text-code text-fg-3" title={issue.path}>
                            {issue.path}
                          </code>
                        )}
                        {archivableIssue(rowOf(issue.model)) ? (
                          <span className="mt-1 w-fit">
                            <Button
                              size="sm"
                              disabled={busy}
                              onClick={() => {
                                const item = items.find((candidate) => candidate.key === issue.model);
                                if (item !== undefined) archive.ask(item);
                              }}
                            >
                              {t('settings.diagnostics.check.archive')}
                            </Button>
                          </span>
                        ) : null}
                      </div>
                    </li>
                  ))}
            </ul>
            {extra === '' || issues.length > 0 ? null : (
              <p className="m-0 max-w-[72ch] text-xs leading-[18px] break-words whitespace-pre-wrap text-fg-3">
                {t('settings.diagnostics.check.said', { sentence: extra })}
              </p>
            )}
          </div>
        )}
      </div>
      {archive.asking === null ? null : (
        <ArchiveDialog
          item={archive.asking}
          rows={dashboard?.models.models ?? []}
          settings={product?.catalog.settings ?? null}
          productDir={product?.paths.models ?? ''}
          onArchive={archive.archive}
          onClose={archive.close}
          onCloseAutoFocus={() => undefined}
        />
      )}
      {!bulk || kept.length === 0 ? null : (
        <BulkArchiveDialog
          names={kept.map((row) => (row.display_name === '' ? row.key : row.display_name))}
          busy={busy}
          onConfirm={() => {
            void archiveAll(kept.map((row) => row.key));
          }}
          onClose={() => {
            if (!busy) setBulk(false);
          }}
        />
      )}
    </SetRow>
  );
}
