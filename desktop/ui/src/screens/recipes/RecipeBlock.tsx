// The recipe block of the model page: the tested settings for this model, with where they were
// measured always beside them. Applying them stages typed edits on the page and nothing else: the
// preview of the library answers for them, the page's bar says what saving would do and saves, and
// "Discard" takes them back. A recipe for a larger card arrives adjusted to this PC and says so; a
// recipe that needs a build the standard engine lacks offers the upstream values with a switch.
import { ArrowUpRight, Check } from 'lucide-react';
import { memo, useMemo, useState } from 'react';
import { useNavigate } from 'react-router';

import type { ProfileFacts } from '../../api/expert';
import type { ModelRow } from '../../api';
import type { Recipe, RecipeFit } from '../../api/recipes';
import { ENGINES } from '../../app/routes';
import { Button } from '../../components/ui/Button';
import { Card, CardHeader } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { Note } from '../../components/ui/Note';
import { Switch } from '../../components/ui/Switch';
import { Cell, HeadCell, Table } from '../../components/ui/Table';
import { Tag } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import { rowEngineName } from '../engines/words';
import type { I18n } from '../../i18n';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import type { ModelDetail } from '../model-detail/useModelDetail';
import { useProfileFacts } from '../model-detail/expert/useProfileFacts';
import { recipesOfRow } from './match';
import { AdjustedLine, ProvenanceLine } from './parts';
import { changeCount, isStaged, needOf, plansOf, stagedBy, valuesOf, type Plan } from './values';
import { useRecipes } from './useRecipes';
import { settingName, summaryOf, valueWords } from './words';

/** The id of the place the block fills; the model page names it so that a test and a link can find it. */
export const RECIPE_BLOCK_ID = 'md-recipe';

function statusWords(plan: Plan, staged: boolean, i18n: I18n): string {
  const { t } = i18n;
  switch (plan.status) {
    case 'change':
      return staged ? t('recipes.block.status.staged') : '';
    case 'same':
      return t('recipes.block.status.same');
    case 'raw':
      return staged ? t('recipes.block.status.staged') : t('recipes.block.status.rawWhich', { arg: plan.detail });
    case 'locked':
      return `${t('recipes.block.status.locked')}${plan.detail === '' ? '' : `${SPACE}${MIDDLE_DOT}${SPACE}${plan.detail}`}`;
    case 'absent':
      return t('recipes.block.status.absent');
    case 'unmapped':
      return t('recipes.block.status.unmapped');
    case 'build':
      return t('recipes.block.status.build', { build: plan.detail });
  }
}

/** Where a value differs from the file's: lowered for this PC, or the upstream value. */
function originWords(plan: Plan, i18n: I18n): string {
  const { value } = plan;
  if (value.origin === 'recipe') return '';
  const was = value.was === null ? i18n.t('recipes.value.unset') : valueWords(value.key, value.was, i18n);
  return value.origin === 'fitted' ? i18n.t('recipes.block.lowered', { was }) : i18n.t('recipes.block.upstream.measured', { measured: was });
}

/** One setting of the recipe. It says the same for every step of the memory slider but the one that stages the recipe's own memory, so it is drawn for that one only. */
const PlanRow = memo(function PlanRow({ plan, staged }: { readonly plan: Plan; readonly staged: boolean }) {
  const i18n = useI18n();
  const { value, now } = plan;
  const settled = plan.status === 'same' || ((plan.status === 'change' || plan.status === 'raw') && staged);
  // The line under the name: where the value differs from the file's, and what keeps it from being applied.
  const notes = [originWords(plan, i18n), plan.status === 'change' && !staged ? '' : statusWords(plan, staged, i18n)].filter((note) => note !== '');
  return (
    <tr data-setting={value.key} className="group/row align-top">
      <Cell className="py-2.5">
        <span className="block text-fg">{settingName(value.key, i18n)}</span>
        {notes.length === 0 ? null : (
          <span className={settled ? 'mt-0.5 flex items-start gap-1 text-xs leading-[18px] text-fg-2' : 'mt-0.5 block text-xs leading-[18px] text-fg-3'}>
            {settled ? <Icon icon={Check} size={12} className="mt-[3px] text-good" /> : null}
            <span>{notes.join(`${SPACE}${MIDDLE_DOT}${SPACE}`)}</span>
          </span>
        )}
      </Cell>
      <Cell numeric className="py-2.5 text-fg">
        {valueWords(value.key, value.value, i18n)}
      </Cell>
      <Cell numeric muted className="py-2.5">
        {now === null ? i18n.t('recipes.value.unset') : valueWords(value.key, now, i18n)}
      </Cell>
    </tr>
  );
});

/** The recipe's settings, one row each: the table says what the recipe and the page hold, and a step of the slider that does not stage the recipe changes none of it. */
const PlanTable = memo(function PlanTable({ plans, staged, label }: { readonly plans: readonly Plan[]; readonly staged: boolean; readonly label: string }) {
  const { t } = useI18n();
  return (
    <Table aria-label={label} className="border-t border-line">
      <colgroup>
        <col />
        <col style={{ width: '136px' }} />
        <col style={{ width: '112px' }} />
      </colgroup>
      <thead>
        <tr>
          <HeadCell>{t('recipes.block.setting')}</HeadCell>
          <HeadCell>{t('recipes.block.recipe')}</HeadCell>
          <HeadCell>{t('recipes.block.now')}</HeadCell>
        </tr>
      </thead>
      <tbody>
        {plans.map((plan) => (
          <PlanRow key={plan.value.key} plan={plan} staged={staged} />
        ))}
      </tbody>
    </Table>
  );
});

interface CardProps {
  readonly recipe: Recipe;
  readonly fit: RecipeFit | null;
  readonly detail: ModelDetail;
  readonly facts: ProfileFacts | null;
}

/** The values the upstream fallback changes, as "setting: q8_0 instead of turbo3" lines. */
function differences(recipe: Recipe, i18n: I18n): readonly string[] {
  const need = recipe.requires[0];
  if (need === undefined) return [];
  return need.fallback.map((knob) => {
    const measured = recipe.knobs.find((candidate) => candidate.key === knob.key)?.value ?? null;
    return i18n.t('recipes.block.upstream.differs', {
      setting: settingName(knob.key, i18n),
      recipe: valueWords(knob.key, knob.value, i18n),
      measured: measured === null ? i18n.t('recipes.value.unset') : valueWords(knob.key, measured, i18n),
    });
  });
}

const Needs = memo(function Needs({ recipe, upstream, onUpstream }: { readonly recipe: Recipe; readonly upstream: boolean; readonly onUpstream: (on: boolean) => void }) {
  const i18n = useI18n();
  const { t } = i18n;
  const navigate = useNavigate();
  const need = needOf(recipe);
  if (need === null) return null;
  const reason = recipe.requires[0]?.reason ?? '';
  return (
    <div data-slot="recipe-needs" className="grid gap-2 border-t border-line px-4 py-3">
      <Note lead={t('recipes.block.needsLead', { build: need.build })}>{reason === '' ? (need.fallback ? t('recipes.needs.fallback') : t('recipes.block.fallback.none')) : reason}</Note>
      {need.fallback ? (
        <div className="grid gap-1 pl-6">
          <Switch
            checked={upstream}
            onCheckedChange={onUpstream}
            label={<b className="font-medium">{t('recipes.block.upstream.label')}</b>}
          />
          <p className="m-0 text-xs leading-[18px] text-fg-3">
            {t('recipes.block.upstream.hint')}
            {SPACE}
            {differences(recipe, i18n).join(SPACE)}
          </p>
        </div>
      ) : (
        <div className="pl-6">
          <Button
            size="sm"
            icon={ArrowUpRight}
            onClick={() => {
              void navigate(ENGINES.path);
            }}
          >
            {t('recipes.block.fallback.engines')}
          </Button>
        </div>
      )}
    </div>
  );
});

interface HeadProps {
  readonly recipe: Recipe;
  readonly fit: RecipeFit | null;
  readonly row: ModelRow;
  /** The memory of this PC's card, in MiB, when the page knows it. */
  readonly thisMib: number | null;
  readonly engineMatches: boolean;
}

/** What the recipe is and where it was measured, and that another engine measured it: none of it follows the memory the slider is at. */
const RecipeHead = memo(function RecipeHead({ recipe, fit, row, thisMib, engineMatches }: HeadProps) {
  const i18n = useI18n();
  const { t } = i18n;
  return (
    <>
      <CardHeader level={2} title={t('recipes.block.title')} meta={t('recipes.block.lead')} />
      <div className="grid gap-1.5 px-4 pt-3.5 pb-3">
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1">
          <b className="font-medium">{recipe.label}</b>
          {recipe.quant === '' ? null : <Tag>{recipe.quant}</Tag>}
          {recipe.status === 'example' ? <Tag>{t('recipes.kind.example')}</Tag> : null}
        </div>
        {recipe.summary === '' ? null : <p className="m-0 max-w-[72ch] text-fg-2">{summaryOf(recipe, i18n)}</p>}
        <ProvenanceLine recipe={recipe} />
        <AdjustedLine recipe={recipe} fit={fit} thisMib={thisMib} always />
        {engineMatches ? null : (
          <Note className="mt-1">{t('recipes.block.otherEngine', { measured: recipe.provenance.backend_revision === '' ? recipe.backend : recipe.provenance.backend_revision, engine: rowEngineName(i18n, row) })}</Note>
        )}
      </div>
    </>
  );
});

function RecipeCard({ recipe, fit, detail, facts }: CardProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const need = needOf(recipe);
  const [upstream, setUpstream] = useState(need?.fallback === true);
  const values = useMemo(() => valuesOf(recipe, fit, upstream), [recipe, fit, upstream]);
  const plans = useMemo(() => plansOf(values, { gated: detail.gated, baseline: detail.baseline }, facts), [values, detail.gated, detail.baseline, facts]);
  const count = changeCount(plans);
  const staged = isStaged(plans, detail.staged);
  const engineMatches = recipe.backend === 'unknown' || recipe.backend === detail.row.engine_family;
  const name = recipe.label;
  const stage = (): void => {
    const { context, edits } = stagedBy(plans);
    if (context !== null) detail.stageContext(context);
    if (edits.length > 0) detail.setExpert(edits);
  };
  const off = !engineMatches || count === 0 || detail.apply.busy || staged;
  const nothing = plans.every((plan) => plan.status === 'same');
  return (
    <Card id={`${RECIPE_BLOCK_ID}-${recipe.id}`} aria-label={t('recipes.block.label', { name })} data-slot="recipe">
      <RecipeHead recipe={recipe} fit={fit} row={detail.row} thisMib={detail.shown?.gpu.total_mib ?? null} engineMatches={engineMatches} />
      {engineMatches ? (
        <>
          <PlanTable plans={plans} staged={staged} label={t('recipes.block.label', { name })} />
          <Needs recipe={recipe} upstream={upstream} onUpstream={setUpstream} />
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2 border-t border-line px-4 py-3">
            <Button variant="secondary" disabled={off} onClick={stage}>
              {staged ? t('recipes.block.status.staged') : t('recipes.block.use')}
            </Button>
            <p role="status" className="m-0 min-w-0 flex-1 basis-[240px] text-xs leading-[18px] text-fg-3">
              {staged
                ? i18n.tn('recipes.block.staged', count)
                : count === 0
                  ? nothing
                    ? t('recipes.block.nothing')
                    : t('recipes.block.nothingStageable')
                  : ''}
            </p>
          </div>
        </>
      ) : null}
    </Card>
  );
}

/**
 * The recipes of this model, one card each, or nothing: a daemon that cannot read recipes, or a model
 * no recipe is about, leaves the place empty and without room.
 */
export function RecipeBlock({ detail }: { readonly detail: ModelDetail }) {
  const suggestions = useRecipes();
  const { facts } = useProfileFacts(detail.row.key, `${detail.row.engine_family} ${detail.row.backend_runtime}`);
  const mine = useMemo(() => (suggestions.state === 'ready' ? recipesOfRow(detail.row, suggestions.recipes) : []), [suggestions, detail.row]);
  if (suggestions.state !== 'ready' || mine.length === 0) return null;
  return (
    <div className="mt-8 grid gap-4">
      {mine.map((recipe) => (
        <RecipeCard key={recipe.id} recipe={recipe} fit={suggestions.fits[recipe.id] ?? null} detail={detail} facts={facts} />
      ))}
    </div>
  );
}
