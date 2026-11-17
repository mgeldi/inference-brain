// The three choices of the Simple view under the slider: the preset, the picture reader and the
// thinking. Each reads what the launch has, offers what the engine can take, and says in words why a
// choice is not offered. The preset is the cards of `PresetCards.tsx`, which
// keep this control's id, its radiogroup and its words.
import type { ReactNode } from 'react';

import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { Switch } from '../../components/ui/Switch';
import { Note } from '../../components/ui/Note';
import { useI18n } from '../../i18n/react';
import { cn } from '../../lib/cn';
import { SPACE } from '../../lib/symbols';
import { bytesText } from '../models/words';
import { THINKING_IDS, thinkingIds, thinkingKindOf, thinkingOffer, type ThinkingId } from './choices';
import { controlId } from './controls';
import { KNOB, valueOf } from './knobs';
import { PresetCards } from './PresetCards';
import { settled, type Settled } from './settled';
import type { ModelDetail } from './useModelDetail';
import { rowEngineName } from '../engines/words';
import { thinkingName, whyNot } from './words';

const HEADING = 'm-0 text-sm font-semibold';
/** What stands in a place whose state is still being read. */
const DASH = '\u2013';

function isThinking(value: string): value is ThinkingId {
  return THINKING_IDS.some((id) => id === value);
}

function Head({ title, info, hint }: { readonly title: ReactNode; readonly info?: ReactNode; readonly hint?: string | null }) {
  return (
    <div className="mb-2.5 flex items-center gap-1.5">
      <h4 className={HEADING}>{title}</h4>
      {info}
      {hint === undefined || hint === null ? null : <span className="ml-auto text-xs text-fg-3">{hint}</span>}
    </div>
  );
}

export function PresetControl({ detail }: { readonly detail: ModelDetail }) {
  return <PresetCards detail={detail} />;
}

/**
 * The "Understand images" row: the switch, which is live for every model that can read images and is
 * one action of its own (`vision.ts`, `useApply`), and the line under it that says what it does. A
 * model or an engine that has no switch says why in the same place.
 */
export const VisionControl = settled(function VisionControl({ detail }: { readonly detail: Settled }) {
  const i18n = useI18n();
  const { t } = i18n;
  const { vision } = detail;
  const waiting = detail.baseline === null;
  const words = i18n.dynamic(`modelDetail.vision.${vision.line}`, vision.size === null ? {} : { size: bytesText(vision.size, i18n) });
  return (
    <div id={controlId('vision')} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-1">
      <div className="min-w-0">
        <h4 className={HEADING}>
          {t('modelDetail.vision.title')}
          {SPACE}
          <span className="font-normal text-fg-3">{t('modelDetail.vision.term')}</span>
        </h4>
      </div>
      {vision.hasSwitch ? (
        <Switch
          ariaLabel={t('modelDetail.vision.title')}
          checked={vision.on}
          disabled={waiting || detail.apply.busy}
          onCheckedChange={detail.setVision}
          className="row-span-2"
        />
      ) : null}
      <p className={cn('m-0 min-w-0 text-xs text-fg-3', !vision.hasSwitch && 'col-span-2')}>{waiting ? DASH : words}</p>
    </div>
  );
});

/** What the engine's thinking is, under the choices: a level for the requests that name none, or a switch with no levels. */
function LevelNote({ detail }: { readonly detail: Settled }) {
  const { t } = useI18n();
  const kind = thinkingKindOf(detail.gated);
  if (kind === 'budget') return null;
  return <p className="mt-2.5 mb-0 text-xs text-fg-3">{t(kind === 'level' ? 'modelDetail.thinking.levelNote' : 'modelDetail.thinking.switchNote')}</p>;
}

export const ThinkingControl = settled(function ThinkingControl({ detail }: { readonly detail: Settled }) {
  const i18n = useI18n();
  const { t } = i18n;
  // A row registered from a download carries no capability words, and its file says in its chat
  // template whether the model thinks: the file's answer makes the choice capable too, and only a
  // file that states no template leaves the row's capabilities to decide alone. A row with no
  // capability words whose file says nothing (a .ninfer file, a model folder) is not known not to
  // think: NInfer's Qwen3 thinks by default, and its page said "does not think".
  const unknown = detail.thinks === null && detail.row.capabilities.length === 0;
  const capable = detail.row.capabilities.includes('reasoning') || detail.thinks === true || unknown;
  const reading = detail.thinking;
  const title = (
    <>
      {t('modelDetail.thinking.title')}
      {SPACE}
      <span className="font-normal text-fg-3">{t('modelDetail.thinking.term')}</span>
    </>
  );
  // An engine with no thinking setting has no level to show: the apps that ask choose it, or the model does.
  if (reading.kind === 'unknown') {
    const engine = rowEngineName(i18n, detail.row);
    const words = !capable ? t('modelDetail.thinking.notCapable') : detail.baseline === null ? DASH : t('modelDetail.thinking.unknown', { engine });
    return (
      <div id={controlId('thinking')}>
        <Head title={title} />
        <p className="m-0 text-xs text-fg-3">{words}</p>
      </div>
    );
  }
  const switchOnly = thinkingKindOf(detail.gated) === 'switch';
  const offers = thinkingIds(detail.gated).map((id) => ({ id, offer: thinkingOffer(detail.gated, id) }));
  const blocked = offers.find((entry) => !entry.offer.ok);
  const reason = !capable ? t('modelDetail.thinking.notCapable') : blocked === undefined ? null : whyNot(i18n, blocked.offer, 'thinking');
  const chosen = reading.value;
  const unset = [KNOB.reasoningMode, KNOB.reasoningBudget].every((name) => valueOf(detail.gated, name) === null);
  const hint = !capable || chosen !== null ? null : unset ? t('modelDetail.thinking.unset') : t('modelDetail.thinking.custom');
  return (
    <div id={controlId('thinking')}>
      <Head title={title} hint={hint} />
      <SegmentedControl<ThinkingId | ''>
        block
        label={t('modelDetail.thinking.label')}
        value={chosen ?? ''}
        disabled={!capable || detail.apply.busy || detail.baseline === null}
        options={offers.map(({ id, offer }) => ({ value: id, label: thinkingName(i18n, id, switchOnly), disabled: !offer.ok }))}
        onValueChange={(value) => {
          if (isThinking(value)) detail.setThinking(value);
        }}
      />
      {chosen === null || !capable ? null : <p className="mt-2.5 mb-0 text-xs text-fg-3">{t(`modelDetail.thinking.${switchOnly && chosen === 'thorough' ? 'on' : chosen}Helper`)}</p>}
      {capable ? <LevelNote detail={detail} /> : null}
      {reason === null ? null : <Note className="mt-2.5">{reason}</Note>}
    </div>
  );
});
