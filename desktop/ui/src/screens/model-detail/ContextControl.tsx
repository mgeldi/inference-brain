// The Memory slider: how much text the model keeps in view, in stops with everyday anchors, a dot
// where the running launch stands, and the plain consequence under it. Beneath it, in the same
// quiet words: the figures that follow the memory (a reply limit and a cache window that the memory
// bounds, lowered when it is) and what the memory and a rope scaling of the row say of each other.
// Beside the value, the price of the memory itself — the cache this setting costs, in the chip's
// tones of the memory card — and under the stops the largest memory the card still holds, with the
// stops past it marked as the ones that no longer stand on the GPU.
import { InfoBubble } from '../../components/ui/InfoBubble';
import { Slider } from '../../components/ui/Slider';
import { PriceChip } from '../../components/state/PriceChip';
import { Tag } from '../../components/ui/Tag';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { EN_DASH, SPACE } from '../../lib/symbols';
import { ANCHORS, holdsOf, indexOfStop, wordsOf } from './context';
import { fitsUpTo, toneOfVerdict } from './costs';
import { controlId } from './controls';
import { placementOf } from './expert/profile';
import { liftSentence } from './liftWords';
import { inZone } from './reach';
import { reachWords, type ReachWords } from './reachWords';
import type { ModelDetail } from './useModelDetail';
import { kText } from './words';
import { MIB_PER_GIB, gbFromMib } from '../../lib/size';


/** The chip beside the value: what this memory costs, and the card's reading of the whole launch. */
function memoryChip(i18n: I18n, detail: ModelDetail) {
  const { t, format } = i18n;
  const cache = detail.shown?.estimate.kv_mib ?? null;
  const verdict = detail.rail?.verdict;
  const spills = verdict?.kind === 'unknown' && detail.rail?.totalMib === null;
  const tone = toneOfVerdict(verdict?.kind ?? 'unknown', spills);
  const card = detail.rail?.capacityMib ?? null;
  const used = detail.rail?.usedMib ?? null;
  const title = (() => {
    if (cache === null) return t('modelDetail.price.titleNoPrice', { reason: t('modelDetail.price.gap.weights_unpriced') });
    if (verdict === undefined || card === null || used === null) return t('modelDetail.price.titleCache', { size: gbFromMib(i18n, cache) });
    if (verdict.kind === 'nofit') return t('modelDetail.price.titleNoFit', { used: format.number(used / MIB_PER_GIB, 1), total: format.number(card / MIB_PER_GIB, 1), over: format.number(verdict.overMib / MIB_PER_GIB, 1) });
    if (verdict.kind === 'tight') return t('modelDetail.price.titleTight', { used: format.number(used / MIB_PER_GIB, 1), total: format.number(card / MIB_PER_GIB, 1), free: format.number(verdict.availableMib / MIB_PER_GIB, 1) });
    if (verdict.kind === 'fits') return t('modelDetail.price.titleFits', { used: format.number(used / MIB_PER_GIB, 1), total: format.number(card / MIB_PER_GIB, 1) });
    return t('modelDetail.rail.noEstimate');
  })();
  return (
    <PriceChip tone={tone} title={title} swatch="cache" className="ml-2">
      {cache === null ? EN_DASH : t('modelDetail.price.gib', { size: format.number(cache / MIB_PER_GIB, 1) })}
    </PriceChip>
  );
}

interface Line {
  readonly text: string;
  readonly className: string;
}

/**
 * The line under the stops: the largest memory the empty card holds (the preview's question: a
 * restart frees the model's own share). Where Auto-Fit can move layers to system memory, the
 * sentence says so and stays quiet; where the launch does not fit at all, the line carries the
 * card's own tone. Where that empty card holds the memory chosen and the model list still says the
 * model uses system memory or does not fit, the list judged what is free now: a second sentence
 * says so, so the two never disagree without a reason.
 */
function limitLine(i18n: I18n, detail: ModelDetail, tokens: number): Line | null {
  const line = emptyCardLine(i18n, detail, tokens);
  const served = detail.row.fit?.verdict ?? null;
  const card = detail.shown?.gpu.total_mib ?? null;
  const fitsEmpty = card !== null && (fitsUpTo(detail.shown, tokens, detail.stops, card) ?? 0) >= tokens;
  if (!fitsEmpty || (served !== 'system_memory' && served !== 'does_not_fit')) return line;
  const verdict = i18n.t(served === 'system_memory' ? 'models.fit.system' : 'models.fit.noFit');
  const now = i18n.t('modelDetail.price.limitNow', { verdict });
  return line === null ? { text: now, className: 'text-fg-3' } : { ...line, text: `${line.text}${SPACE}${now}` };
}

function emptyCardLine(i18n: I18n, detail: ModelDetail, tokens: number): Line | null {
  const { t } = i18n;
  const stops = detail.stops;
  const card = detail.shown?.gpu.total_mib ?? null;
  if (card === null || stops.length === 0) return null;
  const last = stops[stops.length - 1] ?? 0;
  const limit = fitsUpTo(detail.shown, tokens, stops, card);
  if (limit === null) {
    // Nothing of the ladder fits: only a launch the estimate cannot weigh is that quiet.
    if (detail.rail?.verdict.kind === 'nofit') return { text: t('modelDetail.price.limitNone'), className: 'text-bad-fg' };
    return null;
  }
  if (limit >= last) return null;
  const size = kText(i18n, limit);
  // The card's own reading decides the words: a launch that stands whole on the card and is over it
  // says so in red; a launch that leaves weights in system memory names the placement that does it.
  if (detail.rail?.verdict.kind === 'nofit') return { text: t('modelDetail.price.limitNoFit', { size }), className: 'text-bad-fg' };
  const chosen = placementOf(detail.shown);
  if (chosen === 'gpu') return { text: t('modelDetail.price.limitNoFit', { size }), className: 'text-warn-fg' };
  const word = chosen === null ? t('modelExpert.placement.fit') : t(`modelExpert.placement.${chosen}`);
  return { text: t('modelDetail.price.limitSpill', { size, placement: word }), className: 'text-fg-3' };
}

/** The stops as the slider draws them: label, what a screen reader hears, the card's tone, and whether the stop is past the length the model was trained for. */
function sliderStops(i18n: I18n, detail: ModelDetail, limit: number | null, spill: boolean) {
  return detail.stops.map((stop) => {
    const zone = inZone(detail.reach, stop);
    const size = kText(i18n, stop);
    return {
      label: size,
      valueText: i18n.t(zone ? 'modelDetail.context.valueTextExtended' : 'modelDetail.context.valueText', { size }),
      tone: limit !== null && stop > limit ? (spill ? ('offload' as const) : ('over' as const)) : undefined,
      ...(zone ? { zone: 'extended' as const } : {}),
    };
  });
}

/** The information bubble: what the memory is, and, where an extension is on offer, what it does and who describes it. */
function memoryInfo(i18n: I18n, words: ReachWords) {
  return (
    <InfoBubble label={i18n.t('modelDetail.context.infoLabel')}>
      {i18n.t('modelDetail.context.info')}
      {words.info.map((paragraph) => (
        <span key={paragraph} className="mt-1.5 block break-words [overflow-wrap:anywhere]">
          {paragraph}
        </span>
      ))}
    </InfoBubble>
  );
}

/** The line under the slider: what the memory holds, what runs now and, past the trained length, how the extension stands. */
function helperOf(i18n: I18n, detail: ModelDetail, tokens: number, words: ReachWords): string {
  const { t, format } = i18n;
  const gate = detail.contextAvailability;
  if (gate.kind === 'raw') return t('modelDetail.context.rawHelper', { arg: gate.arg });
  if (gate.kind === 'locked') return liftSentence(i18n, gate);
  if (gate.kind === 'absent') return t('modelDetail.context.absent');
  const holds = t(`modelDetail.context.holds.${holdsOf(tokens)}`);
  const base = t('modelDetail.context.helper', { words: format.number(wordsOf(tokens)), holds });
  const { runningContext } = detail;
  const running = runningContext !== null && runningContext !== tokens ? t('modelDetail.context.running', { context: kText(i18n, runningContext) }) : null;
  return [base, words.sentence, running].filter((part): part is string => part !== null).join(SPACE);
}

/** The value beside the title: the memory, its unit, a mark when it is extended, and what it costs. */
function valueOfMemory(i18n: I18n, detail: ModelDetail, tokens: number) {
  const { t } = i18n;
  return (
    <>
      <b>{kText(i18n, tokens)}</b>
      {SPACE}
      {t('modelDetail.context.tokens')}
      {SPACE}
      <span className="text-fg-3">{t('modelDetail.context.term')}</span>
      {detail.extended ? <Tag className="ml-2 align-middle">{t('modelDetail.context.extended.badge')}</Tag> : null}
      {memoryChip(i18n, detail)}
    </>
  );
}

export function ContextControl({ detail }: { readonly detail: ModelDetail }) {
  const i18n = useI18n();
  const { t } = i18n;
  const { stops, contextIndex, runningContext } = detail;
  // A row that states no memory has no stop to stand at: the control says so and draws none.
  if (contextIndex === null) {
    return (
      <div id={controlId('context')}>
        <h4 className="m-0 text-sm font-semibold">{t('modelDetail.context.title')}</h4>
        <p className="mt-2 mb-0 text-xs text-fg-3">{t('modelDetail.context.unknown')}</p>
      </div>
    );
  }
  const gate = detail.contextAvailability;
  const tokens = stops[contextIndex] ?? 0;
  const last = stops[stops.length - 1] ?? 0;
  const words = reachWords(i18n, { reach: detail.reach, extension: detail.extension, tokens, last, edits: detail.edits, expert: detail.staged.expert });
  const aside = 'mt-1.5 mb-0 text-xs text-fg-3';
  const card = detail.shown?.gpu.total_mib ?? null;
  // The stops past what the card holds are marked: grey where Auto-Fit moves them to system
  // memory, red where nothing does. A stop is marked as what happens to it: grey where the launch
  // leaves weights in system memory, red where the card simply cannot take the launch.
  const limit = card === null ? null : fitsUpTo(detail.shown, tokens, stops, card);
  const spill = detail.rail?.verdict.kind !== 'nofit' && placementOf(detail.shown) !== 'gpu';
  const limitNote = limitLine(i18n, detail, tokens);
  return (
    <div id={controlId('context')}>
      <Slider
        label={t('modelDetail.context.title')}
        info={memoryInfo(i18n, words)}
        stops={sliderStops(i18n, detail, limit, spill)}
        index={contextIndex}
        onIndexChange={detail.setContextIndex}
        // A drag that lets go asks for the preview at once; a key waits for the rest of the keys, as a drag does while it moves.
        onCommit={(_, by) => {
          if (by === 'pointer') detail.commitContext();
        }}
        valueLabel={valueOfMemory(i18n, detail, tokens)}
        anchors={ANCHORS.filter((anchor) => anchor.tokens <= last).map((anchor) => ({ index: indexOfStop(stops, anchor.tokens), label: t(`modelDetail.context.${anchor.word}`) }))}
        markerIndex={runningContext === null ? undefined : indexOfStop(stops, runningContext)}
        overriddenBy={gate.kind === 'raw' ? t('modelDetail.context.byRaw') : undefined}
        disabled={gate.kind === 'absent' || gate.kind === 'locked' || detail.apply.busy}
        helper={helperOf(i18n, detail, tokens, words)}
      />
      {words.window === null ? null : <p className={aside}>{words.window}</p>}
      {limitNote === null ? null : <p className={`mt-1.5 mb-0 text-xs ${limitNote.className}`}>{limitNote.text}</p>}
      {words.limit === null ? null : <p className={aside}>{words.limit}</p>}
      {detail.followers.map((figure) => (
        <p key={figure.name} className={aside}>
          {t('modelDetail.context.follows', { name: t(`modelDetail.context.follow.${figure.name}`), size: kText(i18n, figure.tokens) })}
        </p>
      ))}
      {detail.memoryNote === null ? null : (
        <p className={aside}>{t(`modelDetail.context.note.${detail.memoryNote.kind}`, { size: kText(i18n, detail.memoryNote.tokens) })}</p>
      )}
    </div>
  );
}
