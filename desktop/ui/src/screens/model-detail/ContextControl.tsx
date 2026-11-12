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
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { EN_DASH, SPACE } from '../../lib/symbols';
import { ANCHORS, holdsOf, indexOfStop, wordsOf } from './context';
import { fitsUpTo, toneOfVerdict } from './costs';
import { controlId } from './controls';
import { placementOf } from './expert/profile';
import { liftSentence } from './liftWords';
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

export function ContextControl({ detail }: { readonly detail: ModelDetail }) {
  const i18n = useI18n();
  const { t, format } = i18n;
  const { stops, contextIndex, contextAvailability: gate, runningContext } = detail;
  // A row that states no memory has no stop to stand at: the control says so and draws none.
  if (contextIndex === null) {
    return (
      <div id={controlId('context')}>
        <h4 className="m-0 text-sm font-semibold">{t('modelDetail.context.title')}</h4>
        <p className="mt-2 mb-0 text-xs text-fg-3">{t('modelDetail.context.unknown')}</p>
      </div>
    );
  }
  const tokens = stops[contextIndex] ?? 0;
  const raw = gate.kind === 'raw';
  const off = gate.kind === 'absent' || gate.kind === 'locked' || detail.apply.busy;
  const holds = t(`modelDetail.context.holds.${holdsOf(tokens)}`);
  const base = t('modelDetail.context.helper', { words: format.number(wordsOf(tokens)), holds });
  const running =
    runningContext !== null && runningContext !== tokens ? `${SPACE}${t('modelDetail.context.running', { context: kText(i18n, runningContext) })}` : '';
  let helper = `${base}${running}`;
  if (gate.kind === 'raw') helper = t('modelDetail.context.rawHelper', { arg: gate.arg });
  if (gate.kind === 'locked') helper = liftSentence(i18n, gate);
  if (gate.kind === 'absent') helper = t('modelDetail.context.absent');
  const aside = 'mt-1.5 mb-0 text-xs text-fg-3';
  const card = detail.shown?.gpu.total_mib ?? null;
  // The stops past what the card holds are marked: grey where Auto-Fit moves them to system
  // memory, red where nothing does.
  const limit = card === null ? null : fitsUpTo(detail.shown, tokens, stops, card);
  // Past the limit, a stop is marked as what happens to it: grey where the launch leaves weights in
  // system memory, red where the card simply cannot take the launch.
  const spill = detail.rail?.verdict.kind !== 'nofit' && placementOf(detail.shown) !== 'gpu';
  const limitNote = limitLine(i18n, detail, tokens);
  return (
    <div id={controlId('context')}>
      <Slider
        label={t('modelDetail.context.title')}
        info={
          <InfoBubble label={t('modelDetail.context.infoLabel')}>{t('modelDetail.context.info')}</InfoBubble>
        }
        stops={stops.map((stop) => ({
          label: kText(i18n, stop),
          valueText: t('modelDetail.context.valueText', { size: kText(i18n, stop) }),
          tone: limit !== null && stop > limit ? (spill ? ('offload' as const) : ('over' as const)) : undefined,
        }))}
        index={contextIndex}
        onIndexChange={detail.setContextIndex}
        onCommit={detail.commitContext}
        valueLabel={
          <>
            <b>{kText(i18n, tokens)}</b>
            {SPACE}
            {t('modelDetail.context.tokens')}
            {SPACE}
            <span className="text-fg-3">{t('modelDetail.context.term')}</span>
            {memoryChip(i18n, detail)}
          </>
        }
        anchors={ANCHORS.map((anchor) => ({ index: indexOfStop(stops, anchor.tokens), label: t(`modelDetail.context.${anchor.word}`) }))}
        markerIndex={runningContext === null ? undefined : indexOfStop(stops, runningContext)}
        overriddenBy={raw ? t('modelDetail.context.byRaw') : undefined}
        disabled={off}
        helper={helper}
      />
      {limitNote === null ? null : <p className={`mt-1.5 mb-0 text-xs ${limitNote.className}`}>{limitNote.text}</p>}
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
