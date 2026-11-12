// "Suitable for this PC" (models.html, under the legend): the tested suggestions, one row each with
// the fit the library worked out for this PC. A row is a recipe: a model that is already here opens
// its page (where the recipe's settings are staged), one that is not is downloaded through the same
// Hugging Face panel "Add model" has. Every row carries where its values were measured, and says
// when it was adjusted to this PC or needs a build the engine may not have.
import { ArrowRight, Download } from 'lucide-react';
import { useNavigate } from 'react-router';

import type { JobSnapshot, Pair, PurposeList } from '../../api';
import type { Recipe, RecipeFit } from '../../api/recipes';
import { StateGlyph } from '../../components/state/StateGlyph';
import { FitLabel } from '../../components/state/FitLabel';
import { Button } from '../../components/ui/Button';
import { Note } from '../../components/ui/Note';
import { Skeleton } from '../../components/ui/Skeleton';
import { TableFrame } from '../../components/ui/Table';
import { ROW_COLUMN_HIDING } from '../../components/domain/ModelRow';
import { useI18n } from '../../i18n/react';
import { WIZARD } from '../../app/routes';
import { EN_DASH, MIDDLE_DOT, SPACE } from '../../lib/symbols';
import type { ModelItem } from '../models/items';
import { suggestionVerdict } from '../wizard/cards';
import { orderedRecipes, rowOfRecipe } from './match';
import { RecipeFacts } from './parts';
import { useRecipes } from './useRecipes';
import { PairSuggestions } from './PairSuggestions';
import { CELL, GRID } from './suggestionGrid';
import { sizeWords, summaryOf } from './words';
import { sizeText } from '../models/words';
import { RECOMMENDATION_ASK } from '../wizard/nav';

const LINK =
  'rounded-sm font-medium text-fg-2 underline decoration-line-strong underline-offset-2 transition-colors duration-(--ib-duration-fast) hover:text-fg hover:decoration-fg-3';

interface SuggestionsProps {
  /** Every model of the catalog, as the screen lists them: a recipe whose model is one of them is here. */
  readonly items: readonly ModelItem[];
  /** The memory of this PC's card, in MiB, when the screen knows it. */
  readonly gpuMib: number | null;
  readonly onGet: (recipe: Recipe) => void;
  readonly onOpen: (item: ModelItem) => void;
  readonly onBrowse: () => void;
  /** The library's recommendation for this PC and the product's jobs: the rows where no recipe is for this PC. */
  readonly pairs: readonly PurposeList[];
  readonly jobs: readonly JobSnapshot[];
  readonly onGetPair: (pair: Pair) => void;
}

interface RowProps {
  readonly recipe: Recipe;
  readonly fit: RecipeFit | null;
  readonly item: ModelItem | null;
  readonly gpuMib: number | null;
  readonly onGet: (recipe: Recipe) => void;
  readonly onOpen: (item: ModelItem) => void;
}

function Row({ recipe, fit, item, gpuMib, onGet, onOpen }: RowProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const verdict = suggestionVerdict(recipe, fit, i18n);
  const size = (item === null ? undefined : sizeText(item, i18n)) ?? sizeWords(recipe, i18n);
  const here = item !== null;
  return (
    <div
      role="rowgroup"
      data-slot="suggestion"
      className="group/sug relative border-b border-line transition-colors duration-(--ib-duration-fast) last:border-b-0 hover:bg-hover"
    >
      <div role="row" className={`${GRID} items-center pt-3 pb-1`}>
        <div role="cell" className={CELL}>
          <span className="flex min-w-0 items-center gap-2.5">
            <StateGlyph name={item === null ? 'none' : item.glyph} />
            <span className="min-w-0">
              {here ? (
                <button
                  type="button"
                  data-slot="suggestion-name"
                  aria-label={t('recipes.suggestions.openNamed', { model: recipe.label })}
                  onClick={() => {
                    onOpen(item);
                  }}
                  className="block max-w-full truncate text-left text-md leading-5 font-medium after:absolute after:inset-0 after:content-[''] focus-visible:outline-offset-[-2px] focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-iris focus-visible:outline-none"
                >
                  {recipe.label}
                </button>
              ) : (
                <b data-slot="suggestion-name" className="block max-w-full truncate text-md leading-5 font-medium">
                  {recipe.label}
                </b>
              )}
              <span className="block truncate text-xs leading-4 text-fg-3" title={summaryOf(recipe, i18n)}>
                {summaryOf(recipe, i18n)}
              </span>
              <span className="sr-only">{t(here ? 'recipes.suggestions.here' : 'recipes.suggestions.notHere')}</span>
            </span>
          </span>
        </div>
        <div role="cell" className={`${CELL} text-fg-2 ${ROW_COLUMN_HIDING.quant}`}>
          {recipe.quant}
        </div>
        <div role="cell" className={`${CELL} text-right text-fg-2 tabular-nums ${ROW_COLUMN_HIDING.size}`}>
          {size ?? (
            <span title={t('recipes.suggestions.sizeUnknown')}>
              <span aria-hidden="true">{EN_DASH}</span>
              <span className="sr-only">{t('recipes.suggestions.sizeUnknown')}</span>
            </span>
          )}
        </div>
        <div role="cell" className={CELL}>
          <FitLabel tone={verdict.tone} label={verdict.label} />
        </div>
        <div role="cell" className={`${CELL} text-right`}>
          <span className="relative z-1 inline-flex">
            {here ? (
              <Button
                size="sm"
                icon={ArrowRight}
                aria-label={t('recipes.suggestions.openNamed', { model: recipe.label })}
                onClick={() => {
                  onOpen(item);
                }}
              >
                {t('recipes.suggestions.open')}
              </Button>
            ) : (
              <Button
                size="sm"
                icon={Download}
                aria-label={t('recipes.suggestions.downloadNamed', { model: recipe.label })}
                onClick={() => {
                  onGet(recipe);
                }}
              >
                {t('recipes.suggestions.download')}
              </Button>
            )}
          </span>
        </div>
      </div>
      <div role="row">
        <div role="cell" className="px-4 pb-3 pl-[42px]">
          <RecipeFacts recipe={recipe} fit={fit} thisMib={gpuMib} />
        </div>
      </div>
    </div>
  );
}

function Skeletons() {
  return (
    <div aria-hidden="true" className="grid gap-3 rounded-xl border border-line bg-surface p-4">
      <Skeleton className="h-5 w-1/3" />
      <Skeleton className="h-4 w-2/3" />
      <Skeleton className="h-5 w-1/3" />
      <Skeleton className="h-4 w-2/3" />
    </div>
  );
}

export function Suggestions({ items, gpuMib, onGet, onOpen, onBrowse, pairs, jobs, onGetPair }: SuggestionsProps) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const suggestions = useRecipes();
  const rows = items.map((item) => item.row);
  return (
    <section aria-labelledby="models-suggestions" className="mt-10">
      <div className="mb-3 flex flex-wrap items-baseline gap-x-2.5 gap-y-1">
        <h2 id="models-suggestions" className="m-0 text-sm font-semibold">
          {t('recipes.suggestions.title')}
        </h2>
        <span className="ml-auto text-xs text-fg-3">
          {t('recipes.suggestions.lead')}
          {SPACE}
          <button type="button" onClick={onBrowse} className={LINK}>
            {t('recipes.suggestions.browse')}
          </button>
          {SPACE}
          {MIDDLE_DOT}
          {SPACE}
          {/* The way back to the setup's recommendation, with its sizes, times and engines. */}
          <button type="button" data-slot="open-recommendation" onClick={() => void navigate(WIZARD.path, { state: RECOMMENDATION_ASK })} className={LINK}>
            {t('nav.recommend')}
          </button>
        </span>
      </div>
      {suggestions.state === 'loading' ? (
        <div aria-busy="true">
          <span className="sr-only">{t('recipes.suggestions.loading')}</span>
          <Skeletons />
        </div>
      ) : suggestions.state !== 'ready' || suggestions.recipes.length === 0 ? (
        // No tuning recipe is for this PC (the shipped ones are examples): the recommendation's pairs
        // are the suggestions, and the note says why there are none only when it has none either.
        <PairSuggestions
          lists={pairs}
          jobs={jobs}
          rows={rows}
          onGet={onGetPair}
          empty={
            <Note>
              {t(
                suggestions.state === 'unavailable'
                  ? 'recipes.suggestions.unavailable'
                  : suggestions.state === 'failed'
                    ? 'recipes.suggestions.failed'
                    : 'recipes.suggestions.none',
              )}
            </Note>
          }
        />
      ) : (
        <TableFrame role="table" aria-label={t('recipes.suggestions.label')}>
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
          {orderedRecipes(suggestions.recipes, rows).map((recipe) => {
            const row = rowOfRecipe(recipe, rows);
            return (
              <Row
                key={recipe.id}
                recipe={recipe}
                fit={suggestions.fits[recipe.id] ?? null}
                item={row === null ? null : (items.find((candidate) => candidate.key === row.key) ?? null)}
                gpuMib={gpuMib}
                onGet={onGet}
                onOpen={onOpen}
              />
            );
          })}
        </TableFrame>
      )}
    </section>
  );
}
