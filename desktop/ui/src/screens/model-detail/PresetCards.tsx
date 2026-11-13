// The preset choice as cards (ft2-preset-cards.html): three cards, each naming **what the preset
// really sets** — the memory-cache precision and the look-ahead, read off the bundle `choices.ts`
// writes for this model's file, never words the card invents — and each carrying its own fit line,
// priced by the same estimate as the memory card beside the page. A preset whose memory the card
// does not hold is locked, with the reason in its foot and the largest memory that would fit. When
// the knobs are none of the three, one wide card states the values that are set and from where, and
// offers the way back. Under all of it one line states what a preset does NOT set: the memory, the
// thinking and the placement are the page's own controls, so the cards claim nothing they do not do.
import { TriangleAlert } from 'lucide-react';

import type { CostOption } from '../../api/costs';
import { Button } from '../../components/ui/Button';
import { Icon } from '../../components/ui/Icon';
import { InfoBubble } from '../../components/ui/InfoBubble';
import { Note } from '../../components/ui/Note';
import { OptionCard, OptionGroup } from '../../components/domain/OptionCard';
import { PriceChip } from '../../components/state/PriceChip';
import { StateGlyph } from '../../components/state/StateGlyph';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { SPACE } from '../../lib/symbols';
import { PRESET_IDS, presetOffer, presetOf, presetsClearable, presetsUnset, plain, type PresetId } from './choices';
import { COST_ID, cacheBits, chipTone, fitsUpTo, presetSettings, spillsInWords } from './costs';
import { controlId } from './controls';
import { KNOB, valueOf } from './knobs';
import { layersOf, placementOf } from './expert/profile';
import { otherOnCard } from './rail';
import { kText, noHeadWords, presetHelper, presetName, whyNot } from './words';
import type { ModelDetail } from './useModelDetail';
import { MIB_PER_GIB } from '../../lib/size';

const HEADING = 'm-0 text-sm font-semibold';
const DASH = '\u2013';

/** The words of the two things a preset sets, in the order its bundle states them. */
function settingWords(i18n: I18n, id: PresetId, detail: ModelDetail): readonly string[] {
  return presetSettings(detail.gated, id, detail.mtpHead ?? null).map((setting) => {
    if (setting.kind === 'cache') return i18n.t('modelDetail.preset.cacheBits', { bits: setting.bits });
    if (setting.kind === 'ahead') return i18n.t('modelDetail.preset.ahead', { depth: setting.depth });
    return i18n.t('modelDetail.preset.noAhead');
  });
}

/** The same words for the launch as it stands, for the card that is none of the three. */
function currentWords(i18n: I18n, detail: ModelDetail): readonly string[] {
  const cache = valueOf(detail.shown, KNOB.kvK) ?? valueOf(detail.shown, KNOB.kv);
  const mode = plain(KNOB.speculativeMode, valueOf(detail.shown, KNOB.speculativeMode));
  const depth = valueOf(detail.shown, KNOB.speculativeDepth);
  const words = cache === null ? [] : [i18n.t('modelDetail.preset.cacheBits', { bits: cacheBits(cache) })];
  words.push(mode === 'mtp' && depth !== null ? i18n.t('modelDetail.preset.ahead', { depth }) : i18n.t('modelDetail.preset.noAhead'));
  return words;
}

/** The chip's tooltip: the reading the memory card gives of the same launch, in one line. */
function chipTitle(i18n: I18n, price: CostOption, used: number, card: number): string {
  const { t, format } = i18n;
  const usedText = format.number(used / MIB_PER_GIB, 1);
  const total = format.number(card / MIB_PER_GIB, 1);
  if (price.verdict.state === 'nofit') {
    return t('modelDetail.price.titleNoFit', { used: usedText, total, over: format.number(price.verdict.shortfall_mib / MIB_PER_GIB, 1) });
  }
  if (price.verdict.state === 'tight') {
    return t('modelDetail.price.titleTight', { used: usedText, total, free: format.number(price.verdict.free_mib / MIB_PER_GIB, 1) });
  }
  return t('modelDetail.price.titleFits', { used: usedText, total });
}

interface FootProps {
  readonly i18n: I18n;
  readonly price: CostOption | undefined;
  /** The preset is not offered at all: the foot says there is no price, and the reason. */
  readonly blocked?: string | null;
  /** What other programs hold on the card: the figure the rail puts on top of the launch's own. */
  readonly otherMib: number;
  readonly card: number | null;
  readonly tokens: number;
  readonly stops: readonly number[];
  /** The preset of the launch that runs now, when this card is not the chosen one. */
  readonly running: boolean;
}

/** The foot of a card: the verdict of that preset's launch, with the figure that backs it. */
function PresetFoot({ i18n, price, blocked, otherMib, card, tokens, stops, running }: FootProps) {
  const { t, format } = i18n;
  if (price === undefined) {
    if (blocked !== null && blocked !== undefined) {
      // Nothing was priced because the option is not offered: a dash with the reason, not a wait.
      return (
        <PriceChip tone="unknown" title={blocked}>
          {t('modelDetail.price.unavailable')}
        </PriceChip>
      );
    }
    // The same height as the chip it turns into, so a card does not move when its price arrives.
    return <span className="inline-flex min-h-5 items-center text-xs text-fg-3">{t('modelDetail.price.pending')}</span>;
  }
  const tone = chipTone(price);
  const spills = spillsInWords(price);
  const used = price.gpu_mib === null ? null : price.gpu_mib + otherMib;
  const over = price.verdict.state === 'nofit' ? price.verdict.shortfall_mib : 0;
  const word = running
    ? t('modelDetail.preset.runningNow')
    : spills
      ? t('modelDetail.preset.spill')
      : tone === 'nofit'
        ? t('modelDetail.preset.nofit', { over: format.number(over / MIB_PER_GIB, 1) })
        : tone === 'tight'
          ? t('modelDetail.preset.tight')
          : tone === 'neutral'
            ? t('modelDetail.preset.fits')
            : DASH;
  if (tone === 'nofit' && !running) {
    const fits = fitsUpTo(price, tokens, stops, card);
    return (
      <span className="grid w-full gap-0.5 text-xs">
        <span className="flex items-center gap-1.5 text-bad-fg">
          <StateGlyph name="failed" size={12} />
          <b className="font-medium">{word}</b>
        </span>
        <span className="text-fg-2">
          {fits === null
            ? t('modelDetail.preset.atMemoryNone', { context: kText(i18n, tokens) })
            : t('modelDetail.preset.atMemory', { context: kText(i18n, tokens), max: kText(i18n, fits) })}
        </span>
      </span>
    );
  }
  const lead = spills ? (
    <StateGlyph name="half" size={12} />
  ) : tone === 'tight' ? (
    <Icon icon={TriangleAlert} className="text-warn" />
  ) : tone === 'neutral' ? (
    <StateGlyph name="ready" size={12} />
  ) : null;
  const ram = price.weights_ram_mib;
  const spill = spills && ram !== null;
  return (
    <span className="flex w-full items-center gap-2 text-xs">
      {lead}
      <span className={tone === 'tight' ? 'text-warn-fg' : 'text-fg-2'}>{word}</span>
      {used === null || card === null ? null : (
        <PriceChip
          tone={tone === 'tight' ? 'tight' : tone === 'nofit' ? 'nofit' : 'neutral'}
          title={titleOf(i18n, price, used, card, spill)}
          swatch={spill ? 'offload' : 'weights'}
          className="ml-auto"
        >
          {spill
            ? t('modelDetail.price.gib', { size: format.number(ram / MIB_PER_GIB, 1) })
            : t('modelDetail.price.gibOver', { used: format.number(used / MIB_PER_GIB, 1), total: format.number(card / MIB_PER_GIB, 1) })}
        </PriceChip>
      )}
    </span>
  );
}

/** The chip's tooltip for a foot: the spill says where the weights stand, the rest reads the card. */
function titleOf(i18n: I18n, price: CostOption, used: number, card: number, spill: boolean): string {
  const { t, format } = i18n;
  if (!spill) return chipTitle(i18n, price, used, card);
  return t('modelDetail.price.titleSpill', {
    gpu: format.number((price.gpu_mib ?? 0) / MIB_PER_GIB, 1),
    ram: format.number((price.weights_ram_mib ?? 0) / MIB_PER_GIB, 1),
  });
}

/** The wide card of values that are none of the three: what is set, where it came from, the way back. */
function CustomCard({ detail }: { readonly detail: ModelDetail }) {
  const i18n = useI18n();
  const { t } = i18n;
  const words = currentWords(i18n, detail);
  return (
    <div
      role="group"
      aria-label={t('modelDetail.preset.customTitle')}
      className="mt-3 flex flex-wrap items-center gap-x-3 gap-y-1.5 rounded-lg border border-[color-mix(in_srgb,var(--ib-iris)_55%,transparent)] bg-[image:linear-gradient(var(--ib-iris-soft),var(--ib-iris-soft))] px-3 py-2.5 text-left"
    >
      <span className="flex items-center gap-2">
        <i aria-hidden="true" className="grid size-3.5 place-items-center rounded-full border border-iris">
          <i aria-hidden="true" className="size-1.5 rounded-full bg-iris" />
        </i>
        <b className="text-sm font-medium">{t('modelDetail.preset.customTitle')}</b>
      </span>
      <Dots words={words} />
      <span className="text-xs text-fg-3">{t('modelDetail.preset.customByExpert')}</span>
      <Button
        size="sm"
        variant="ghost"
        className="ml-auto"
        disabled={detail.apply.busy || detail.baseline === null}
        onClick={() => {
          detail.setPreset('balanced');
        }}
      >
        {t('modelDetail.preset.customBack')}
      </Button>
      <p className="m-0 w-full text-xs text-fg-3">{t('modelDetail.preset.customHelper')}</p>
    </div>
  );
}

/** The settings of a preset card, one per line: a card is too narrow for a dotted row, which wrapped
 *  into a stray dot at the start of its second line. */
function Lines({ words }: { readonly words: readonly string[] }) {
  return (
    <span className="flex flex-col items-start gap-y-0.5 text-xs text-fg-3">
      {words.map((word, index) => (
        <span key={`${String(index)}-${word}`}>{word}</span>
      ))}
    </span>
  );
}

/** One line of parts, divided by the middots of the design. */
function Dots({ words, className = 'text-fg-3' }: { readonly words: readonly string[]; readonly className?: string }) {
  return (
    <span className={`flex flex-wrap items-center gap-x-2 text-xs ${className}`}>
      {words.map((word, index) => (
        <span key={`${String(index)}-${word}`} className="flex items-center gap-x-2">
          {index > 0 ? <i aria-hidden="true" className="size-1 rounded-full bg-line-strong" /> : null}
          {word}
        </span>
      ))}
    </span>
  );
}

/** The reason no preset is offered at all: the window's words for the code of the first knob that stops one. */
function gateReason(i18n: I18n, detail: ModelDetail, mtpHead: boolean | null): string | null {
  for (const id of PRESET_IDS) {
    const offer = presetOffer(detail.gated, id, mtpHead);
    if (!offer.ok) return whyNot(i18n, offer, 'preset');
  }
  return null;
}

/** The placement the row has, in the words of the Expert row that owns it. */
function placementWord(i18n: I18n, detail: ModelDetail): string {
  const choice = placementOf(detail.shown);
  if (choice === null) return DASH;
  const label = i18n.t(`modelExpert.placement.${choice}`);
  return choice === 'layers' ? `${label}${SPACE}${String(layersOf(detail.shown) ?? 0)}` : label;
}

export function PresetCards({ detail }: { readonly detail: ModelDetail }) {
  const i18n = useI18n();
  const { t } = i18n;
  const mtpHead = detail.mtpHead ?? null;
  const chosen = detail.preset;
  // The preset of the launch that runs: its card says "Running now" when it is not the chosen one.
  const running = detail.running ? presetOf(detail.baseline, mtpHead) : null;
  const card = detail.shown?.gpu.total_mib ?? null;
  const otherMib = detail.shown === null ? 0 : otherOnCard(detail.shown);
  const tokens = detail.stops[detail.contextIndex ?? 0] ?? 0;
  const reason = gateReason(i18n, detail, mtpHead);
  const thinking = detail.thinking.kind === 'known' && detail.thinking.value !== null ? t(`modelDetail.thinking.${detail.thinking.value}`) : DASH;
  // "No preset" staged: the preset's fields leave the profile at Apply, so the engine's own values apply.
  const usesDefaults = detail.staged.clearPreset || presetsUnset(detail.shown, mtpHead);
  const clearable = !usesDefaults && presetsClearable(detail.baseline, mtpHead);
  const noHead = noHeadWords(i18n, mtpHead, valueOf(detail.shown, KNOB.speculativeDepth));
  const hint = chosen === null ? usesDefaults ? t('modelDetail.preset.none') : t('modelDetail.preset.custom') : null;
  return (
    <div id={controlId('preset')}>
      <div className="mb-2.5 flex items-center gap-1.5">
        <h4 className={HEADING}>{t('modelDetail.preset.title')}</h4>
        <InfoBubble label={t('modelDetail.preset.infoLabel')}>{t('modelDetail.preset.info')}</InfoBubble>
        {hint === null ? null : <span className="ml-auto text-xs text-fg-3">{hint}</span>}
        {clearable ? (
          <Button
            size="sm"
            variant="ghost"
            className={hint === null ? 'ml-auto' : undefined}
            disabled={detail.apply.busy}
            onClick={() => {
              detail.clearPreset();
            }}
          >
            {t('modelDetail.preset.noneChoose')}
          </Button>
        ) : null}
      </div>
      <OptionGroup
        label={t('modelDetail.preset.label')}
        // The cards' fit lines are answers of a read: while it is on its way the group says so.
        aria-busy={detail.costs.known && detail.costs.pending ? 'true' : 'false'}
        className="grid gap-2 @min-[580px]:grid-cols-3"
        value={chosen ?? ''}
        disabled={detail.apply.busy || detail.baseline === null}
        onValueChange={(next) => {
          if (PRESET_IDS.some((id) => id === next)) detail.setPreset(next as PresetId);
        }}
      >
        {PRESET_IDS.map((id) => {
          const price = detail.costs.prices.get(COST_ID.preset(id));
          const nofit = chipTone(price) === 'nofit';
          return (
            <OptionCard
              key={id}
              value={id}
              title={presetName(i18n, id)}
              // A preset whose memory the card does not hold is locked with its own reason, in its
              // foot. A preset the engine cannot offer at all is locked quietly: that reason belongs
              // to the group and is said once, under the cards.
              disabled={nofit || reason !== null}
              description={<Lines words={settingWords(i18n, id, detail)} />}
              footer={
                <PresetFoot
                  i18n={i18n}
                  price={price}
                  blocked={reason}
                  otherMib={otherMib}
                  card={card}
                  tokens={tokens}
                  stops={detail.stops}
                  running={running === id && chosen !== id}
                />
              }
            />
          );
        })}
      </OptionGroup>
      {chosen === null && !usesDefaults ? <CustomCard detail={detail} /> : null}
      {chosen === null ? null : <p className="mt-2.5 mb-0 text-xs text-fg-3">{presetHelper(i18n, chosen, mtpHead)}</p>}
      {noHead === null ? null : <p className="mt-2.5 mb-0 text-xs text-fg-3">{noHead}</p>}
      {reason === null ? null : <Note className="mt-2.5">{reason}</Note>}
      <p className="mt-2.5 mb-0 text-xs text-fg-3">
        <b className="font-medium text-fg-2">{t('modelDetail.preset.sharedLead')}</b>
        {SPACE}
        {t('modelDetail.preset.shared', { context: kText(i18n, tokens), thinking, placement: placementWord(i18n, detail) })}
      </p>
      {detail.costs.known ? null : <Note className="mt-2.5">{t('modelDetail.price.unknown')}</Note>}
    </div>
  );
}
