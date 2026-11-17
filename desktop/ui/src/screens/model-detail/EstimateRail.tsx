// The sticky rail: where the memory goes, drawn as rails and said in words, recomputed from the
// preview whenever a control moves. It shows the library's estimate and nothing of its own: a
// preview that did not come says so, and a verdict it cannot give says why it cannot.
import { Card, CardBody } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { InfoBubble } from '../../components/ui/InfoBubble';
import { Note } from '../../components/ui/Note';
import { Verdict, type VerdictState } from '../../components/state/Verdict';
import { MemoryRail, type RailSegment } from '../../components/domain/MemoryRail';
import type { RailKind } from '../../components/domain/memory';
import { Skeleton } from '../../components/ui/Skeleton';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { DASH, MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { KNOB, availability } from './knobs';
import { ramShortOf, type RailModel, type RailPart, type VerdictModel } from './rail';
import type { ModelDetail } from './useModelDetail';
import { kText } from './words';
import { MIB_PER_GIB, gbFromMib, gbText, placementFromMib, tenthsOf } from '../../lib/size';

const PARTS: readonly { readonly part: RailPart; readonly kind: RailKind; readonly label: 'weights' | 'cache' | 'engine' | 'other' | 'over' }[] = [
  { part: 'weights', kind: 'weights', label: 'weights' },
  { part: 'cache', kind: 'cache', label: 'cache' },
  { part: 'engine', kind: 'engine', label: 'engine' },
  { part: 'other', kind: 'other', label: 'other' },
  { part: 'over', kind: 'over', label: 'over' },
];


function segmentsOf(rail: RailModel, i18n: I18n): readonly RailSegment[] {
  const { t, format } = i18n;
  // With no estimate there are no parts of the launch to draw: a row of 0,0 would read as a figure.
  // A model drawn by one figure (its share while it runs, its served need while it does not) is
  // the model and the rest.
  const shown = (part: RailPart): boolean =>
    part === 'over' ? rail.parts.over > 0 : rail.totalMib !== null || part === 'other' || (part === 'weights' && rail.modelMib !== null);
  const list = PARTS.filter(({ part }) => shown(part));
  // The legend's figures add up to the head; the part past the card is no part of it. A served need
  // the daemon placed is said whole beside the other programs, though the head stays at the card.
  const summed = list.filter(({ part }) => part !== 'over');
  const tenths = tenthsOf(summed.map(({ part }) => rail.parts[part]));
  return list.map(({ part, kind, label }) => {
    const at = summed.findIndex((entry) => entry.part === part);
    return {
      kind,
      amount: rail.drawn[part] / MIB_PER_GIB,
      label: t(`modelDetail.rail.${label}`),
      valueText: format.number(at < 0 ? rail.parts[part] / MIB_PER_GIB : (tenths[at] ?? 0), 1),
    };
  });
}

/** The system memory row, as the card's: the model's part in the model colour and the other apps, their sum at the head. */
function ramSegmentsOf(rail: RailModel, i18n: I18n): readonly RailSegment[] {
  const { t, format } = i18n;
  const [model = 0, other = 0] = tenthsOf([rail.ram.modelMib, rail.ram.otherMib]);
  return [
    ...(rail.ram.modelMib > 0
      ? [{ kind: 'weights' as const, amount: rail.ram.modelMib / MIB_PER_GIB, label: t('modelDetail.rail.weights'), valueText: format.number(model, 1) }]
      : []),
    { kind: 'other' as const, amount: rail.ram.otherMib / MIB_PER_GIB, label: t('modelDetail.rail.other'), valueText: format.number(other, 1) },
  ];
}

interface VerdictWords {
  readonly state: VerdictState;
  readonly statement: string;
  readonly meta: string | null;
  /** A longer reason for a verdict that cannot be given. */
  readonly reason: string | null;
}

/** vLLM's own share of the card when the row states no `--gpu-memory-utilization` (`launcher::fit::share`). */
const VLLM_DEFAULT_SHARE = 0.9;

/**
 * The engine takes a share of the card at its start, whatever the model needs (vLLM's
 * `--gpu-memory-utilization`): the page says so, and its "no estimate" names no reason that is not
 * this one ("part of the model sits in system memory" for a model wholly on the card).
 */
export function reservesCard(row: { readonly backend_kind: string }): boolean {
  return row.backend_kind === 'vllm';
}

export function verdictWords(rail: RailModel, i18n: I18n, reserves = false): VerdictWords {
  const { t } = i18n;
  if (rail.modelMib !== null) return figureWords(rail, i18n);
  const verdict: VerdictModel = rail.verdict;
  const capacity = rail.capacityMib ?? 0;
  switch (verdict.kind) {
    case 'fits':
      return {
        state: 'ready',
        statement: t('modelDetail.rail.fits'),
        meta: t('modelDetail.rail.fitsMeta', {
          used: i18n.format.number(rail.usedMib / MIB_PER_GIB, 1),
          total: gbFromMib(i18n, capacity),
          free: gbFromMib(i18n, verdict.spareMib),
        }),
        reason: null,
      };
    case 'tight': {
      // The words follow the figures: a launch past the whole card is moved in part to
      // system memory by the engine; one within the card needs more than is free now.
      const need = rail.totalMib ?? 0;
      const figures = { need: gbFromMib(i18n, need), free: gbFromMib(i18n, verdict.availableMib), total: gbFromMib(i18n, capacity) };
      const spill = capacity > 0 && need > capacity;
      return {
        state: 'half',
        statement: t(spill ? 'modelDetail.rail.tightSpill' : 'modelDetail.rail.tight'),
        meta: t(spill ? 'modelDetail.rail.tightSpillMeta' : 'modelDetail.rail.tightMeta', figures),
        reason: null,
      };
    }
    case 'nofit':
      return {
        state: 'failed',
        statement: t('modelDetail.rail.nofit'),
        meta: t('modelDetail.rail.nofitMeta', { over: gbFromMib(i18n, verdict.overMib) }),
        reason: null,
      };
    case 'unknown':
      return {
        state: 'unknown',
        statement: t('modelDetail.rail.unknown'),
        meta: null,
        reason: verdict.why === 'no-card' ? t('modelDetail.rail.noCard') : reserves ? null : t('modelDetail.rail.noEstimate'),
      };
  }
}

/**
 * A model drawn by one figure. While it runs: the served need of the saved row and what the model
 * holds of the card now, two figures, each named. While it does not: the fit of the served need
 * against the card as a switch leaves it, and what it would leave free.
 */
function figureWords(rail: RailModel, i18n: I18n): VerdictWords {
  const { t } = i18n;
  const { plan } = rail;
  const placement = plan === null ? null : placementFromMib(i18n, plan.cardMib, plan.ramMib);
  if (rail.measured || plan === null || placement === null) {
    return {
      state: plan === null || plan.verdict === 'gpu' ? 'ready' : 'half',
      statement: placement ?? t('modelDetail.rail.fits'),
      meta: t('modelDetail.rail.holdsMeta', { model: gbFromMib(i18n, rail.modelMib ?? 0), total: gbFromMib(i18n, rail.capacityMib ?? 0) }),
      reason: null,
    };
  }
  // A launch the daemon judged to fit may still leave the host less system memory than its reserve once
  // the programs running now are counted: the class of "not enough free now", with the system memory's
  // figures (the system may close other programs when it runs short, which is what this verdict is for).
  const short = ramShortOf(plan, rail.ram);
  if (short !== null) {
    return {
      state: 'half',
      statement: t('modelDetail.rail.tight'),
      meta: t('modelDetail.rail.tightRamMeta', { need: gbFromMib(i18n, short.needMib), free: gbFromMib(i18n, short.freeMib), reserve: gbFromMib(i18n, short.reserveMib) }),
      reason: null,
    };
  }
  // The figures the head and the legend say, in tenths: what stays free is the card less the head.
  // The plan is the daemon's fit verdict and the page keeps it: the head is drawn within the card
  // (`railOf`), so a fitting need reads "Passt", with 0,0 free where it takes the rest.
  const [model = 0, other = 0] = tenthsOf([rail.modelMib ?? 0, rail.otherMib]).map((gb) => Math.round(gb * 10));
  const free = tenths(rail.capacityMib ?? 0) - (model + other);
  const gb = (count: number): string => gbText(i18n, Math.max(0, count) / 10);
  return {
    state: plan.verdict === 'gpu' ? 'ready' : 'half',
    statement: t('modelDetail.rail.fits'),
    meta: t('modelDetail.rail.planMeta', { placement, free: gb(free) }),
    reason: null,
  };
}

/** A size in MiB as the whole tenths of a GB the page says it with. */
function tenths(mib: number): number {
  return Math.round((mib / MIB_PER_GIB) * 10);
}

function Pools({ rail }: { readonly rail: RailModel }) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const known = rail.totalMib !== null;
  const figure = !known && rail.modelMib !== null;
  const capacity = rail.capacityMib;
  const gpuSummary =
    capacity === null || !(known || figure)
      ? t('modelDetail.rail.summaryUnknown')
      : t(rail.measured ? 'modelDetail.rail.summaryInUse' : 'modelDetail.rail.summary', { used: gbFromMib(i18n, rail.usedMib), total: gbFromMib(i18n, capacity) });
  const ramUsed = rail.ram.modelMib + rail.ram.otherMib;
  return (
    <>
      <MemoryRail
        pool={capacity === null ? t('modelDetail.rail.gpuUnknown') : t('modelDetail.rail.gpu', { size: gbFromMib(i18n, capacity) })}
        used={known || figure ? format.number(rail.usedMib / MIB_PER_GIB, 1) : DASH}
        capacityText={t('unit.gigabyte')}
        capacity={(capacity ?? 0) / MIB_PER_GIB}
        segments={segmentsOf(rail, i18n)}
        summary={gpuSummary}
        columns={2}
      />
      <MemoryRail
        pool={rail.ram.totalMib === null ? t('modelDetail.rail.ram', { size: DASH }) : t('modelDetail.rail.ram', { size: gbFromMib(i18n, rail.ram.totalMib) })}
        used={rail.ram.totalMib === null ? DASH : format.number(ramUsed / MIB_PER_GIB, 1)}
        capacityText={t('unit.gigabyte')}
        capacity={Math.max(rail.ram.totalMib ?? 0, ramUsed) / MIB_PER_GIB}
        segments={ramSegmentsOf(rail, i18n)}
        summary={t('modelDetail.rail.ramSummary', {
          total: rail.ram.totalMib === null ? DASH : gbFromMib(i18n, rail.ram.totalMib),
          other: gbFromMib(i18n, rail.ram.otherMib),
        })}
        columns={rail.ram.modelMib > 0 ? 2 : 1}
      />
    </>
  );
}

function Ways({ detail, rail }: { readonly detail: ModelDetail; readonly rail: RailModel }) {
  const i18n = useI18n();
  const { t } = i18n;
  const restOffered = availability(detail.baseline, KNOB.placementMode).kind === 'editable';
  const showRest = restOffered && (rail.verdict.kind === 'nofit' || detail.staged.placeRest);
  const fixTokens = rail.verdict.kind === 'nofit' ? detail.memoryFix : null;
  if (!showRest && fixTokens === null) return null;
  return (
    <div role="group" aria-label={t('modelDetail.rail.fixLabel')} className="flex flex-wrap items-center gap-1.5">
      {fixTokens === null ? null : (
        <Button size="sm" variant="secondary" onClick={detail.fixMemory}>
          {t('modelDetail.rail.fixMemory', { size: kText(i18n, fixTokens) })}
        </Button>
      )}
      {showRest ? (
        <Button size="sm" variant={detail.staged.placeRest ? 'secondary' : 'ghost'} aria-pressed={detail.staged.placeRest} onClick={detail.toggleRest}>
          {detail.staged.placeRest ? t('modelDetail.rail.fixRestDone') : t('modelDetail.rail.fixRest')}
        </Button>
      ) : null}
    </div>
  );
}

function Loading() {
  return (
    <div aria-hidden="true" className="grid gap-4">
      <Skeleton className="h-10 w-full" />
      <Skeleton className="h-10 w-full" />
      <Skeleton className="h-9 w-full" />
    </div>
  );
}

/** What a screen reader hears when the verdict changes. */
function announced(words: VerdictWords): string {
  return [words.statement, words.meta ?? words.reason ?? ''].filter((part) => part !== '').join(`${SPACE}${MIDDLE_DOT}${SPACE}`);
}

export function EstimateRail({ detail }: { readonly detail: ModelDetail }) {
  const i18n = useI18n();
  const { t } = i18n;
  const { rail } = detail;
  const reserves = reservesCard(detail.row);
  const words = rail === null ? null : verdictWords(rail, i18n, reserves);
  return (
    <Card aria-labelledby="md-rail-title" aria-busy={detail.pending}>
      <div className="flex h-(--ib-row-kv) items-center gap-2 border-b border-line px-4">
        <h2 id="md-rail-title" className="m-0 text-sm font-semibold">
          {t('modelDetail.rail.title')}
        </h2>
        <span className="flex items-center gap-1 text-xs text-fg-3">
          {t('modelDetail.rail.estimate')}
          <InfoBubble label={t('modelDetail.rail.infoLabel')}>{t('modelDetail.rail.info')}</InfoBubble>
        </span>
      </div>
      <CardBody className="grid grid-cols-[minmax(0,1fr)] gap-4">
        {rail === null || words === null ? (
          detail.error === null ? (
            <Loading />
          ) : (
            <Note>{detail.error === '' ? t('modelDetail.rail.errorNone') : t('modelDetail.rail.error', { words: detail.error })}</Note>
          )
        ) : (
          <>
            <Pools rail={rail} />
            <Verdict state={words.state} statement={words.statement} meta={words.meta ?? undefined} wrapMeta />
            {words.reason === null ? null : <Note>{words.reason}</Note>}
            {reserves ? <Note>{t('modelDetail.rail.reservesCard', { share: i18n.format.percent(VLLM_DEFAULT_SHARE) })}</Note> : null}
            <Ways detail={detail} rail={rail} />
            {detail.error === null ? null : (
              <Note>{detail.error === '' ? t('modelDetail.rail.errorNone') : t('modelDetail.rail.error', { words: detail.error })}</Note>
            )}
            <p role="status" className="sr-only">
              {detail.pending ? t('modelDetail.rail.working') : announced(words)}
            </p>
          </>
        )}
      </CardBody>
    </Card>
  );
}
