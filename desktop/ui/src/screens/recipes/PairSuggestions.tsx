// The recommendation's pairs as the rows of "Suitable for this PC", where the tuning recipes have none
// for this PC (`pairRows.ts` says which and why). A row is the pair as the setup wizard words it:
// the model's name and summary, its quant, its size, where it runs, and the line of quality, speed and
// memory under it. Its action is the one-button setup of that pair (engine, download, preparation,
// row and start, `IbApi.pairs`), and a pair the setup cannot do by itself, or a shell without it, is
// downloaded through the Hugging Face panel "Add model" has. While its setup runs the row says so.
import { Download, Rocket } from 'lucide-react';
import { useState, type ReactNode } from 'react';

import type { JobSnapshot, ModelRow, Pair, PurposeList } from '../../api';
import { useApi } from '../../app/AppContext';
import type { FitTone } from '../../components/state/FitLabel';
import { FitLabel } from '../../components/state/FitLabel';
import { StateGlyph } from '../../components/state/StateGlyph';
import { StatusPill } from '../../components/state/StatusPill';
import { Button } from '../../components/ui/Button';
import { TableFrame } from '../../components/ui/Table';
import { ROW_COLUMN_HIDING } from '../../components/domain/ModelRow';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { wordsOfRejection } from '../engines/jobs';
import { bytesText } from '../models/words';
import { requestOf } from '../wizard/pairs';
import { compactWords } from '../wizard/pairWords';
import { pairSuggestionsOf, runningSetupOf } from './pairRows';
import { CELL, GRID } from './suggestionGrid';

/** Where a pair runs, as the fit column of the models says it. */
function placementVerdict(pair: Pair, i18n: I18n): { readonly tone: FitTone; readonly label: string } {
  switch (pair.placement?.kind) {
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
  readonly onGet: (pair: Pair) => void;
}

function PairRow({ pair, running, onGet }: RowProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const [starting, setStarting] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const request = pair.setup.kind === 'one_button' ? requestOf(pair) : null;
  const verdict = placementVerdict(pair, i18n);
  const setUp = (): void => {
    if (request === null || api.pairs === undefined) return;
    setStarting(true);
    setRefusal(null);
    api.pairs.setUp(request).then(
      () => {
        setStarting(false);
      },
      (rejection: unknown) => {
        setRefusal(wordsOfRejection(rejection));
        setStarting(false);
      },
    );
  };
  const action =
    running !== null ? (
      <StatusPill state="loading" label={t('recipes.suggestions.settingUp')} />
    ) : request !== null && api.pairs !== undefined ? (
      <Button size="sm" icon={Rocket} busy={starting} aria-label={t('recipes.suggestions.setUpNamed', { model: pair.label })} onClick={setUp}>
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
              <span className="block truncate text-xs leading-4 text-fg-3" title={summaryOf(pair, i18n)}>
                {summaryOf(pair, i18n)}
              </span>
              <span className="sr-only">{t('recipes.suggestions.notHere')}</span>
            </span>
          </span>
        </div>
        <div role="cell" className={`${CELL} text-fg-2 ${ROW_COLUMN_HIDING.quant}`}>
          {pair.quant}
        </div>
        <div role="cell" className={`${CELL} text-right text-fg-2 tabular-nums ${ROW_COLUMN_HIDING.size}`}>
          {pair.size_bytes === null ? t('recipes.suggestions.sizeUnknown') : bytesText(pair.size_bytes, i18n)}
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
          {compactWords(i18n, pair)}
          {refusal === null ? null : (
            <p role="alert" className="m-0 mt-1 text-bad-fg">
              {refusal}
            </p>
          )}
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
  if (pairs.length === 0) return <>{empty}</>;
  return (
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
        <PairRow key={pair.id} pair={pair} running={runningSetupOf(pair, jobs)} onGet={onGet} />
      ))}
    </TableFrame>
  );
}
