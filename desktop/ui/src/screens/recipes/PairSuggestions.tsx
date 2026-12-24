// The recommendation's pairs as the rows of "Suitable for this PC", where the tuning recipes have none
// for this PC (`pairRows.ts` says which and why). A row is the pair as the setup wizard words it:
// the model's name and summary, its quant, its size, where it runs, and the line of quality, speed and
// memory under it. Its action opens the setup's own recommendation step with that pair chosen, so the
// one-button setup (engine, download, preparation, row and start, `IbApi.pairs`) is the one the setup
// shows: its size and time before the start, its progress and its cancel that asks first. A
// pair the setup cannot do by itself, or a shell without it, is downloaded through the Hugging Face
// panel "Add model" has. While its setup runs the row's button leads to that progress.
import { Download, Rocket } from 'lucide-react';
import type { ReactNode } from 'react';
import { useEffect } from 'react';
import { useNavigate } from 'react-router';

import type { JobSnapshot, ModelRow, Pair, PurposeList } from '../../api';
import { useApi } from '../../app/AppContext';
import { WIZARD } from '../../app/routes';
import type { FitTone } from '../../components/state/FitLabel';
import { FitLabel } from '../../components/state/FitLabel';
import { StateGlyph } from '../../components/state/StateGlyph';
import { Button } from '../../components/ui/Button';
import { Note } from '../../components/ui/Note';
import { TableFrame } from '../../components/ui/Table';
import { ROW_COLUMN_HIDING } from '../../components/domain/ModelRow';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import type { WizardAsk } from '../wizard/nav';
import { bytesText } from '../models/words';
import { shownKind } from '../wizard/pairs';
import { compactWords } from '../wizard/pairWords';
import { forgetStarted, pairOfId, readStarted, setUpIn, startedStateOf } from './interruptedSetup';
import { pairSuggestionsOf, runningSetupOf } from './pairRows';
import { CELL, GRID } from './suggestionGrid';

/** Where a pair runs, as the fit column of the models says it. */
function placementVerdict(pair: Pair, i18n: I18n): { readonly tone: FitTone; readonly label: string } {
  switch (pair.placement === null ? null : shownKind(pair.placement)) {
    case 'card':
      return { tone: 'good', label: i18n.t('models.fit.gpu') };
    case 'experts_in_memory':
    case 'processor':
      return { tone: 'half', label: i18n.t('models.fit.system') };
    default:
      return { tone: 'idle', label: i18n.t('models.fit.unknown') };
  }
}

/** The pair's summary in the page's language. */
function summaryOf(pair: Pair, i18n: I18n): string {
  return i18n.language === 'de' && pair.summary_de !== '' ? pair.summary_de : pair.summary;
}

interface RowProps {
  readonly pair: Pair;
  readonly running: JobSnapshot | null;
  /** Its setup was running when the app ended: the row offers to continue it. */
  readonly interrupted: boolean;
  readonly onGet: (pair: Pair) => void;
}

function PairRow({ pair, running, interrupted, onGet }: RowProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const navigate = useNavigate();
  const oneButton = pair.setup.kind === 'one_button' && api.pairs !== undefined;
  const verdict = placementVerdict(pair, i18n);
  const openSetup = (): void => {
    const ask: WizardAsk = { step: 'recommend', pair: pair.id };
    void navigate(WIZARD.path, { state: ask });
  };
  const action =
    running !== null ? (
      <Button size="sm" busy aria-label={t('recipes.suggestions.settingUpNamed', { model: pair.label })} onClick={openSetup}>
        {t('recipes.suggestions.settingUp')}
      </Button>
    ) : oneButton && interrupted ? (
      <Button size="sm" icon={Rocket} aria-label={t('recipes.suggestions.resumeNamed', { model: pair.label })} onClick={openSetup}>
        {t('recipes.suggestions.resume')}
      </Button>
    ) : oneButton ? (
      <Button size="sm" icon={Rocket} aria-label={t('recipes.suggestions.setUpNamed', { model: pair.label })} onClick={openSetup}>
        {t('recipes.suggestions.setUp')}
      </Button>
    ) : (
      <Button
        size="sm"
        icon={Download}
        aria-label={t('recipes.suggestions.downloadNamed', { model: pair.label })}
        onClick={() => {
          onGet(pair);
        }}
      >
        {t('recipes.suggestions.download')}
      </Button>
    );
  return (
    <div role="rowgroup" data-slot="pair-suggestion" className="relative border-b border-line last:border-b-0">
      <div role="row" className={`${GRID} items-center pt-3 pb-1`}>
        <div role="cell" className={CELL}>
          <span className="flex min-w-0 items-center gap-2.5">
            <StateGlyph name="none" />
            <span className="min-w-0">
              <b data-slot="suggestion-name" className="block max-w-full truncate text-md leading-5 font-medium">
                {pair.label}
              </b>
              <span data-slot="suggestion-summary" className="block text-xs leading-4 text-fg-3 [overflow-wrap:anywhere]">
                {summaryOf(pair, i18n)}
              </span>
              <span className="sr-only">{t('recipes.suggestions.notHere')}</span>
            </span>
          </span>
        </div>
        <div role="cell" className={`${CELL} text-fg-2 ${ROW_COLUMN_HIDING.quant}`}>
          {pair.quant}
        </div>
        <div role="cell" className={`${CELL} text-right whitespace-nowrap text-fg-2 tabular-nums ${ROW_COLUMN_HIDING.size}`}>
          {pair.size_bytes === null ? t('recipes.suggestions.sizeUnknown') : bytesText(pair.size_bytes + (pair.prepare_bytes ?? 0), i18n)}
        </div>
        <div role="cell" className={CELL}>
          <FitLabel tone={verdict.tone} label={verdict.label} />
        </div>
        <div role="cell" className={`${CELL} text-right`}>
          <span className="relative z-1 inline-flex">{action}</span>
        </div>
      </div>
      <div role="row">
        <div role="cell" className="px-4 pb-3 pl-[42px] text-xs leading-4 text-fg-3">
          {oneButton && interrupted && running === null ? <span className="block text-warn-fg">{t('recipes.suggestions.interrupted')}</span> : null}
          {compactWords(i18n, pair)}
        </div>
      </div>
    </div>
  );
}

interface PairSuggestionsProps {
  readonly lists: readonly PurposeList[];
  readonly jobs: readonly JobSnapshot[];
  /** The rows of the catalog: a pair whose model is one of them is not offered again. */
  readonly rows: readonly ModelRow[];
  readonly onGet: (pair: Pair) => void;
  /** What the section shows when the recommendation has no pair to add. */
  readonly empty: ReactNode;
}

/** The table of the recommendation's pairs, or `empty` when it has none that is not already here. */
export function PairSuggestions({ lists, jobs, rows, onGet, empty }: PairSuggestionsProps) {
  const { t } = useI18n();
  const pairs = pairSuggestionsOf(lists, rows);
  const started = startedStateOf(readStarted(), jobs, setUpIn(lists, rows));
  useEffect(() => {
    if (started.kind === 'ended') forgetStarted();
  }, [started.kind]);
  // A cut-off setup of a pair this table does not list (its model is here by now, say) is said above it.
  const elsewhere =
    started.kind === 'interrupted' && !pairs.some((pair) => pair.id === started.pair) ? pairOfId(lists, started.pair) : null;
  const notice = elsewhere === null ? null : <InterruptedNote pair={elsewhere} />;
  if (pairs.length === 0) return notice === null ? <>{empty}</> : <>{notice}{empty}</>;
  return (
    <>
    {notice}
    <TableFrame role="table" aria-label={t('recipes.suggestions.pairsLabel')}>
      <div role="row" className={`${GRID} h-(--ib-row-head) items-center border-b border-line bg-panel text-xs text-fg-3`}>
        <div role="columnheader" className={CELL}>
          {t('recipes.suggestions.model')}
        </div>
        <div role="columnheader" className={`${CELL} ${ROW_COLUMN_HIDING.quant}`}>
          {t('recipes.suggestions.format')}
        </div>
        <div role="columnheader" className={`${CELL} text-right ${ROW_COLUMN_HIDING.size}`}>
          {t('recipes.suggestions.size')}
        </div>
        <div role="columnheader" className={CELL}>
          {t('recipes.suggestions.fit')}
        </div>
        <div role="columnheader" className={CELL}>
          <span className="sr-only">{t('recipes.suggestions.action')}</span>
        </div>
      </div>
      {pairs.map((pair) => (
        <PairRow
          key={pair.id}
          pair={pair}
          running={runningSetupOf(pair, jobs)}
          interrupted={started.kind === 'interrupted' && started.pair === pair.id}
          onGet={onGet}
        />
      ))}
    </TableFrame>
    </>
  );
}

/** The setup of `pair` the end of the app cut off, with the button that continues it. */
function InterruptedNote({ pair }: { readonly pair: Pair }) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const ask: WizardAsk = { step: 'recommend', pair: pair.id };
  return (
    <Note tone="warn" className="mb-3" lead={pair.label}>
      {t('recipes.suggestions.interrupted')}{' '}
      <Button size="sm" icon={Rocket} aria-label={t('recipes.suggestions.resumeNamed', { model: pair.label })} onClick={() => void navigate(WIZARD.path, { state: ask })}>
        {t('recipes.suggestions.resume')}
      </Button>
    </Note>
  );
}
