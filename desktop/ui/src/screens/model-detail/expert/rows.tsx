// The rows of the typed profile. Each reads the knobs it owns from the preview (with what is staged
// in place), offers only what the engine can take, and says why the rest is dimmed: the window's own
// words for the code of a locked knob (the library's sentence behind a lead for a code it has none
// for), the raw argument that holds it, or that the engine has none. A
// choice stages typed edits; nothing is saved until the bar's button is pressed.
import { memo, useEffect, useState } from 'react';

import { closesChoice, lockOf, type OptionLock } from '../../../api/expert';
import type { KnobState } from '../../../api/preview';
import { Button } from '../../../components/ui/Button';
import { Field, Input, Stepper } from '../../../components/ui/Field';
import { Select } from '../../../components/ui/Select';
import { PriceChip } from '../../../components/state/PriceChip';
import { useI18n } from '../../../i18n/react';
import { DASH, MIDDLE_DOT, SPACE } from '../../../lib/symbols';
import { KNOB, valueOf } from '../knobs';
import { SHORT_THINKING_TOKENS } from '../choices';
import { COST_ID, priceOf, priceWords, type ChipTone } from '../costs';
import type { CostOption as CostOptionShape } from '../../../api/costs';
import { liftSentence, liftWords } from '../liftWords';
import { kText } from '../words';
import { ChoiceControl } from './ChoiceControl';
import { AbsentRow, GateNote, ReasonLine, XRow, usable } from './parts';
import {
  COMMON_KV_TYPES,
  FIRST_DEPTH,
  FIRST_LAYERS,
  MAX_DEPTH,
  MAX_LAYERS,
  PLACEMENTS,
  SPECULATIVE,
  X,
  budgetOf,
  declares,
  depthActs,
  depthOf,
  isBudget,
  kvEdits,
  kvOf,
  layersOf,
  lockedKnob,
  placementEdits,
  placementOf,
  rowGate,
  samplingValues,
  slotPolicyOf,
  slotsOf,
  speculativeEdits,
  speculativeOf,
  type Placement,
  type Speculative,
} from './profile';
import type { RowsView } from './view';

/** The segment's value line carries two tones and nothing else: quiet for the rest. */
function toneOf(tone: ChipTone): 'tight' | 'nofit' | undefined {
  return tone === 'tight' || tone === 'nofit' ? tone : undefined;
}

/** What one GPU layer costs, in the line under the stepper, out of the card's own figures. */
function perLayerWords(i18n: ReturnType<typeof useI18n>, price: CostOptionShape | undefined, total: number | null): string | null {
  if (price === undefined || total === null || total <= 0) return null;
  const weights = priceOf(price, 'weightsGpu').mib;
  if (weights === null) return null;
  return i18n.t('modelDetail.price.perLayer', { size: i18n.format.number(weights / 1024 / total, 2) });
}

/** The way out a locked knob names. */
function linkOf(knob: KnobState): string | undefined {
  return knob.gate.state === 'locked' ? knob.gate.link : undefined;
}

const NAME = 'text-fg-2';
const SMALL = 'text-xs text-fg-3';

// --- placement ---------------------------------------------------------------------------------

/** The price of each option the page draws, by the page's own id (`useOptionCosts`): the rows that draw a price are handed them, and the others are not drawn again for an answer that brings them. */
export type Prices = ReadonlyMap<string, CostOptionShape>;

export const PlacementRow = memo(function PlacementRow({ view, prices }: { readonly view: RowsView; readonly prices: Prices }) {
  const i18n = useI18n();
  const { t } = i18n;
  const gate = view.gate('placement');
  const choice = placementOf(view.preview);
  const layers = layersOf(view.preview);
  const total = view.facts?.layers ?? null;
  const off = !usable(gate) || view.busy;
  const rules = lockedKnob(view.preview, X.offloadRules);
  // The price of the layer count the row states, for the chip beside the stepper, and the weight of
  // one layer, for the line that says what a step costs.
  const chip = priceWords(i18n, prices.get(COST_ID.placement('layers')), 'placement');
  const perLayer = perLayerWords(i18n, prices.get(COST_ID.placement('gpu')), total);
  if (gate.kind === 'absent') return <AbsentRow id="md-x-placement" title={t('modelExpert.placement.title')} hint={t('modelExpert.placement.hint')} />;
  return (
    <XRow id="md-x-placement" title={t('modelExpert.placement.title')} hint={t('modelExpert.placement.hint')}>
      <ChoiceControl<Placement>
        label={t('modelExpert.placement.label')}
        value={choice ?? ''}
        placeholder={t('modelExpert.placement.custom')}
        disabled={off}
        tall
        options={PLACEMENTS.map((id) => {
          const price = priceWords(i18n, prices.get(COST_ID.placement(id)), 'placement');
          return { value: id, label: t(`modelExpert.placement.${id}`), valueText: price.text, valueTitle: price.title, tone: toneOf(price.tone) };
        })}
        onValueChange={(next) => {
          view.stage(placementEdits(next, layers ?? total ?? FIRST_LAYERS));
        }}
      />
      <p className={`m-0 ${SMALL}`}>{t('modelDetail.price.gpuRam')}</p>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <span className={NAME}>{t('modelExpert.placement.layerCount')}</span>
        <Stepper
          value={layers ?? total ?? FIRST_LAYERS}
          min={0}
          max={total ?? MAX_LAYERS}
          disabled={off || choice !== 'layers'}
          labels={{ decrease: t('modelExpert.speculative.fewer'), increase: t('modelExpert.speculative.more'), value: t('modelExpert.placement.layerCount') }}
          onValueChange={(next) => {
            view.stage(placementEdits('layers', next));
          }}
        />
        <span className={SMALL}>
          {total === null ? null : (
            <>
              {t('modelExpert.placement.layersOf', { total })}
              {SPACE}
              {MIDDLE_DOT}
              {SPACE}
            </>
          )}
          {t('modelExpert.placement.layersOnly')}
        </span>
        {/* The chip of a layer count the row does not use stays quiet by its own tone, not by an
            opacity that takes the contrast out of the figure. */}
        <PriceChip tone={choice === 'layers' ? chip.tone : 'unknown'} title={chip.title} swatch="weights">
          {chip.text}
        </PriceChip>
      </div>
      <p className={`m-0 ${SMALL}`}>{t('modelExpert.placement.helper')}</p>
      {perLayer === null ? null : <p className={`m-0 ${SMALL}`}>{perLayer}</p>}
      {rules?.gate.state === 'locked' ? (
        <ReasonLine lead={t('modelExpert.placement.rules')} link={linkOf(rules)}>
          {liftSentence(i18n, rules.gate)}
        </ReasonLine>
      ) : null}
      <GateNote gate={gate} />
    </XRow>
  );
});

// --- the cache precision -----------------------------------------------------------------------

function lockWords(i18n: ReturnType<typeof useI18n>, lock: OptionLock, active: string): string {
  const { t } = i18n;
  switch (lock.code) {
    case 'needs_build':
      return lock.build === null ? t('modelExpert.lock.needsBuildNone', { active }) : t('modelExpert.lock.needsBuild', { build: lock.build, active });
    case 'no_draft_model':
      return t('modelExpert.lock.noDraft');
    case 'unsupported':
      return t('modelExpert.lock.unsupported');
    case 'unknown':
      return t('modelExpert.lock.unknown');
  }
}

/** The lead of a lock's line: a verdict says the choice is not available, "cannot tell" says only that. */
function lockLead(i18n: ReturnType<typeof useI18n>, value: string, lock: OptionLock): string {
  return i18n.t(lock.code === 'unknown' ? 'modelExpert.lock.leadUnknown' : 'modelExpert.lock.lead', { value });
}

export const KvRow = memo(function KvRow({ view, prices }: { readonly view: RowsView; readonly prices: Prices }) {
  const i18n = useI18n();
  const { t } = i18n;
  const gate = view.gate('kv');
  const value = kvOf(view.preview);
  const known = view.facts?.kvTypes ?? [];
  // The common words are llama.cpp's; another engine's own types are not guessed.
  const common = view.detail.row.engine_family === 'llama-cpp' ? COMMON_KV_TYPES : [];
  const types = known.length > 0 ? known : common.map((type) => ({ value: type, lock: null }));
  const extra = [value.k, value.v].filter((type): type is string => type !== null && !types.some((entry) => entry.value === type));
  const options = [...types, ...[...new Set(extra)].map((type) => ({ value: type, lock: null }))];
  const off = !usable(gate) || view.busy;
  const active = view.detail.row.backend_runtime;
  if (gate.kind === 'absent') return <AbsentRow id="md-x-kv" title={t('modelExpert.kv.title')} hint={t('modelExpert.kv.hint')} />;
  return (
    <XRow id="md-x-kv" title={t('modelExpert.kv.title')} hint={t('modelExpert.kv.hint')}>
      {options.length === 0 ? (
        <ReasonLine>{t('modelExpert.kv.unlisted')}</ReasonLine>
      ) : (
        <ChoiceControl<string>
          label={t('modelExpert.kv.label')}
          value={value.both ?? ''}
          placeholder={value.k === null && value.v === null ? t('modelExpert.kv.unset') : undefined}
          disabled={off}
          tall
          options={options.map((option) => {
            const price = priceWords(i18n, prices.get(COST_ID.kv(option.value)), 'cache');
            const lock = option.lock;
            // A locked type says what it is not, and why, in the words of the line under the row.
            if (lock !== null && closesChoice(lock)) {
              return {
                value: option.value,
                label: option.value,
                disabled: true,
                valueText: t('modelDetail.price.locked'),
                valueTitle: `${lockLead(i18n, option.value, lock)}${SPACE}${lockWords(i18n, lock, active)}`,
              };
            }
            return {
              value: option.value,
              label: option.value,
              valueText: price.text,
              valueTitle: price.title,
              tone: toneOf(price.tone),
            };
          })}
          onValueChange={(next) => {
            view.stage(kvEdits(view.preview, next));
          }}
        />
      )}
      {value.both === null && value.k !== null && value.v !== null ? <p className={`m-0 ${SMALL}`}>{t('modelExpert.kv.differs', { k: value.k, v: value.v })}</p> : null}
      {options.flatMap((option) =>
        option.lock === null ? [] : [
          <ReasonLine key={option.value} lead={lockLead(i18n, option.value, option.lock)} link={option.lock.code === 'needs_build' ? 'engines' : undefined}>
            {lockWords(i18n, option.lock, active)}
          </ReasonLine>,
        ],
      )}
      <GateNote gate={gate} />
    </XRow>
  );
});

// --- speculative decoding ----------------------------------------------------------------------

export const SpeculativeRow = memo(function SpeculativeRow({ view, prices }: { readonly view: RowsView; readonly prices: Prices }) {
  const i18n = useI18n();
  const { t } = i18n;
  const gate = view.gate('speculative');
  const mode = speculativeOf(view.preview);
  const depth = depthOf(view.preview);
  const off = !usable(gate) || view.busy;
  const draft = view.facts?.draftModel ?? null;
  // Without facts the page cannot vouch that a matching small model exists, so it does not offer one.
  const draftBlocked = view.facts === null || draft !== null;
  // The other methods the engine's own declaration locks (the draft model has its own line below).
  const locked = SPECULATIVE.flatMap((id) => {
    const lock = id === 'draft' ? null : lockOf(view.facts, 'speculative.mode', id);
    return lock === null ? [] : [{ id, lock }];
  });
  const mtp = view.facts?.mtpHead ?? null;
  // An engine with no method to choose (Strata, PolyStrata) gets no choice of methods it does not
  // have; its draft tokens stand on their own where they act. Where they act on nothing (no method
  // that drafts, a PolyStrata file without a head) they are left out, not drawn disabled.
  const methods = declares(view.preview, KNOB.speculativeMode);
  const showDepth = depthActs(view.preview, mode, mtp);
  const draftWords = draft === null ? t('modelExpert.lock.draftUnknown') : draft.code === 'unknown' ? t('modelExpert.lock.draftUnsure') : lockWords(i18n, draft, view.detail.row.backend_runtime);
  const draftLead = t(draft?.code === 'unknown' ? 'modelExpert.lock.leadUnknown' : 'modelExpert.lock.lead', { value: t('modelExpert.speculative.draft') });
  // The memory the look-ahead head costs at the depth the launch drafts at: the file's own blocks.
  const draftCost = priceWords(i18n, prices.get(COST_ID.depth(depth ?? FIRST_DEPTH)), 'draft');
  if (gate.kind === 'absent') return <AbsentRow id="md-x-speculative" title={t('modelExpert.speculative.title')} hint={t('modelExpert.speculative.hint')} />;
  return (
    <XRow id="md-x-speculative" title={t('modelExpert.speculative.title')} hint={t('modelExpert.speculative.hint')}>
      {methods ? (
        <ChoiceControl<Speculative>
          label={t('modelExpert.speculative.label')}
          value={mode ?? ''}
          placeholder={t('modelExpert.speculative.custom', { mode: valueOf(view.preview, KNOB.speculativeMode) ?? '' })}
          disabled={off}
          options={SPECULATIVE.map((id) => ({
            value: id,
            label: t(`modelExpert.speculative.${id}`),
            disabled: (id === 'draft' && draftBlocked) || locked.some((entry) => entry.id === id && closesChoice(entry.lock)),
          }))}
          onValueChange={(next) => {
            view.stage(speculativeEdits(next));
          }}
        />
      ) : null}
      {showDepth ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
          <span className={NAME}>{t('modelExpert.speculative.depth')}</span>
          <Stepper
            value={depth ?? FIRST_DEPTH}
            min={1}
            max={MAX_DEPTH}
            disabled={off}
            labels={{ decrease: t('modelExpert.speculative.fewer'), increase: t('modelExpert.speculative.more'), value: t('modelExpert.speculative.depthLabel') }}
            onValueChange={(next) => {
              view.stage([{ field: KNOB.speculativeDepth, value: String(next) }]);
            }}
          />
          {mode === 'mtp' ? (
            <PriceChip tone={draftCost.tone} title={draftCost.title} swatch="weights">
              {draftCost.text}
            </PriceChip>
          ) : null}
          {mtp === null || mode !== 'mtp' ? null : <span className={SMALL}>{mtp ? t('modelExpert.speculative.mtpHead') : t('modelExpert.speculative.noMtpHead')}</span>}
        </div>
      ) : null}
      {draftBlocked ? <ReasonLine lead={draftLead}>{draftWords}</ReasonLine> : null}
      {locked.map(({ id, lock }) => (
        <ReasonLine key={id} lead={lockLead(i18n, t(`modelExpert.speculative.${id}`), lock)} link={lock.code === 'needs_build' ? 'engines' : undefined}>
          {lockWords(i18n, lock, view.detail.row.backend_runtime)}
        </ReasonLine>
      ))}
      <GateNote gate={gate} />
    </XRow>
  );
});

// --- slots -------------------------------------------------------------------------------------

/** `perSlot`: the memory one slot has, as the preview in view says it (`perSlotOf`): the one figure of the row that follows the memory, and the answer of the estimate. */
export const SlotsRow = memo(function SlotsRow({ view, perSlot }: { readonly view: RowsView; readonly perSlot: number | null }) {
  const i18n = useI18n();
  const { t } = i18n;
  const gate = rowGate(view.detail.gated, [X.slots]);
  // A launch that states no count runs the engine's own (llama.cpp: four), which the row knows.
  const slots = slotsOf(view.preview) ?? view.detail.row.effective_slots;
  const policy = slotPolicyOf(view.preview);
  const max = view.detail.gated?.max_slots;
  const singleSlot = max === 1;
  const off = view.busy || (!usable(gate) && gate.kind !== 'raw');
  const stage = (next: number) => {
    view.stage([{ field: X.slots, value: String(next) }]);
  };
  if (gate.kind === 'absent') return <AbsentRow id="md-x-slots" title={t('modelExpert.slots.title')} hint={t('modelExpert.slots.hint')} />;
  return (
    <XRow id="md-x-slots" title={t('modelExpert.slots.title')} hint={t('modelExpert.slots.hint')}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        {slots === null && !singleSlot ? (
          <Button size="sm" disabled={off} onClick={() => { stage(1); }}>{t('modelExpert.slots.setCount')}</Button>
        ) : (
          <Stepper
            value={slots ?? 1}
            min={1}
            max={max}
            disabled={off || singleSlot}
            labels={{ decrease: t('modelExpert.slots.fewer'), increase: t('modelExpert.slots.more'), value: t('modelExpert.slots.label') }}
            onValueChange={stage}
          />
        )}
        <span className={`${NAME} tabular-nums`}>
          {perSlot === null ? t('modelExpert.slots.perSlotUnknown') : t('modelExpert.slots.perSlot', { size: kText(i18n, perSlot) })}
        </span>
        {policy === null ? null : <span className={SMALL}>{t(`modelExpert.slots.policy.${policy}`)}</span>}
      </div>
      {gate.kind === 'raw' && !singleSlot ? (
        <ReasonLine>{t('modelExpert.slots.replacesRaw', { args: gate.args.join(SPACE) })}</ReasonLine>
      ) : <GateNote gate={gate} />}
    </XRow>
  );
});

// --- the reasoning budget ----------------------------------------------------------------------

export const ReasoningRow = memo(function ReasoningRow({ view }: { readonly view: RowsView }) {
  const { t } = useI18n();
  const gate = view.gate('reasoning');
  const current = budgetOf(view.preview) ?? '';
  const [draft, setDraft] = useState(current);
  // What the launch has moved (a discard, an apply, a choice above): the field follows it.
  useEffect(() => {
    setDraft((before) => (before.trim().toLowerCase() === current.toLowerCase() ? before : current));
  }, [current]);
  const off = !usable(gate) || view.busy;
  const invalid = draft.trim() !== '' && !isBudget(draft);
  if (gate.kind === 'absent') return <AbsentRow id="md-x-reasoning" title={t('modelExpert.reasoning.title')} hint={t('modelExpert.reasoning.hint')} />;
  return (
    <XRow id="md-x-reasoning" title={t('modelExpert.reasoning.title')} hint={t('modelExpert.reasoning.hint')}>
      <Field label={t('modelExpert.reasoning.label')} className="[&>label]:sr-only" message={invalid ? t('modelExpert.reasoning.invalid') : undefined} tone={invalid ? 'error' : 'neutral'}>
        {(control) => (
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
            <Input
              {...control}
              mono
              numeric
              value={draft}
              disabled={off}
              className="w-28"
              placeholder={DASH}
              onChange={(event) => {
                const text = event.target.value;
                setDraft(text);
                if (isBudget(text)) view.stage([{ field: KNOB.reasoningBudget, value: text.trim().toLowerCase() }]);
              }}
            />
            <span className={SMALL}>
              {t('modelExpert.reasoning.unit')}
              {SPACE}
              {MIDDLE_DOT}
              {SPACE}
              {t('modelExpert.reasoning.helper', { short: SHORT_THINKING_TOKENS })}
            </span>
          </div>
        )}
      </Field>
      <GateNote gate={gate} />
    </XRow>
  );
});

// --- sampling ----------------------------------------------------------------------------------

export const SamplingRow = memo(function SamplingRow({ view }: { readonly view: RowsView }) {
  const { t } = useI18n();
  const gate = view.gate('sampling');
  const sets = view.facts?.samplingSets ?? [];
  const chosen = valueOf(view.preview, X.samplingPreset) ?? '';
  const values = samplingValues(view.preview);
  const off = !usable(gate) || view.busy || sets.length === 0;
  const entries = sets.map((set) => ({ value: set.id, label: set.label }));
  if (gate.kind === 'absent') return <AbsentRow id="md-x-sampling" title={t('modelExpert.sampling.title')} hint={t('modelExpert.sampling.hint')} />;
  const listed = chosen === '' || entries.some((entry) => entry.value === chosen) ? entries : [...entries, { value: chosen, label: chosen }];
  return (
    <XRow id="md-x-sampling" title={t('modelExpert.sampling.title')} hint={t('modelExpert.sampling.hint')}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <Select
          label={t('modelExpert.sampling.label')}
          value={chosen}
          placeholder={t('modelExpert.sampling.none')}
          disabled={off}
          entries={listed}
          onValueChange={(next) => {
            view.stage([{ field: X.samplingPreset, value: next }]);
          }}
        />
        <span className="font-mono text-code text-fg-3 tabular-nums">
          {values.length === 0
            ? t('modelExpert.sampling.values')
            : values.map((entry) => `${entry.name} ${entry.value}`).join(` ${MIDDLE_DOT} `)}
        </span>
      </div>
      {sets.length === 0 && usable(gate) ? <ReasonLine>{t('modelExpert.sampling.unavailable')}</ReasonLine> : null}
      <GateNote gate={gate} />
    </XRow>
  );
});

// --- the vision projector ----------------------------------------------------------------------

export const VisionRow = memo(function VisionRow({ view }: { readonly view: RowsView }) {
  const { t, format } = useI18n();
  const gate = view.gate('vision');
  const { hasSwitch: capable, on } = view.detail.vision;
  const projector = view.facts?.projector ?? null;
  // An engine whose table has no typed setting for images can still have the switch (Edge0: the row's `mmproj` and its launch word
  // are the engine's own): the row then says what the switch says, and not that the engine has no such setting.
  const absent = gate.kind === 'absent';
  if (absent && !capable) return <AbsentRow id="md-x-vision" title={t('modelExpert.vision.title')} hint={t('modelExpert.vision.hint')} />;
  return (
    <XRow id="md-x-vision" title={t('modelExpert.vision.title')} hint={t('modelExpert.vision.hint')}>
      {!capable ? (
        <ReasonLine>{t('modelExpert.vision.none')}</ReasonLine>
      ) : (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
          {projector === null ? (
            <span className={SMALL}>{t('modelExpert.vision.unknown')}</span>
          ) : (
            <>
              <span className="rounded-md border border-line-strong bg-surface-2 px-2 py-1 font-mono text-code">{projector.file}</span>
              {projector.sizeMib === null ? null : <span className={`${SMALL} tabular-nums`}>{format.bytes(projector.sizeMib * 1024 * 1024)}</span>}
            </>
          )}
          <span className={NAME}>{on ? t('modelExpert.vision.on') : t('modelExpert.vision.off')}</span>
          <span className={SMALL}>{t('modelExpert.vision.switch')}</span>
        </div>
      )}
      {absent ? null : <GateNote gate={gate} />}
    </XRow>
  );
});

/** The locked knobs no row names, so that none of the engine's limits is hidden (`otherLocked`). */
export const OtherLockedRow = memo(function OtherLockedRow({ knobs }: { readonly knobs: readonly KnobState[] }) {
  const i18n = useI18n();
  const { t } = i18n;
  if (knobs.length === 0) return null;
  return (
    <XRow id="md-x-locked" title={t('modelExpert.lock.other')} hint={t('modelExpert.lock.otherLead')}>
      {knobs.map((knob) => (
        <ReasonLine key={knob.name} lead={knob.name} link={knob.gate.state === 'locked' ? knob.gate.link : undefined}>
          {knob.gate.state === 'locked' ? liftWords(i18n, knob.gate) ?? knob.gate.reason : ''}
        </ReasonLine>
      ))}
    </XRow>
  );
});
