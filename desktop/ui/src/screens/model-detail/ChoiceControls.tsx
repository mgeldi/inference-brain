// The three choices of the Simple view under the slider: the preset, the picture reader and the
// thinking. Each reads what the launch has, offers what the engine can take, and says in the
// library's words why a choice is not offered. The preset is the cards of `PresetCards.tsx`, which
// keep this control's id, its radiogroup and its words.
import type { ReactNode } from 'react';

import { SegmentedControl } from '../../components/ui/SegmentedControl';
import { Switch } from '../../components/ui/Switch';
import { Note } from '../../components/ui/Note';
import type { I18n } from '../../i18n';
import { useI18n } from '../../i18n/react';
import { SPACE } from '../../lib/symbols';
import { THINKING_IDS, thinkingOffer, visionOffer, type ThinkingId } from './choices';
import { controlId } from './controls';
import { KNOB, thinkingIsLevel, valueOf, visionFlagOf } from './knobs';
import { known } from './reading';
import { PresetCards } from './PresetCards';
import type { ModelDetail } from './useModelDetail';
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

/** The words under the picture reader's switch, or `null` when the switch can be changed and the model can use it. */
function visionReason(detail: ModelDetail, i18n: I18n): string | null {
  if (!detail.row.capabilities.includes('vision')) return i18n.t('modelDetail.vision.notCapable');
  const offer = visionOffer(detail.gated, !visionIsOn(detail));
  if (offer.ok) return null;
  // An engine whose reader is a flag of the row's arguments: say so, and where to change it.
  if (visionFlagOf(detail.gated) !== undefined && offer.why.kind === 'absent') return i18n.t('modelDetail.vision.flag');
  return whyNot(i18n, offer, 'vision');
}

function visionIsOn(detail: ModelDetail): boolean {
  return detail.vision.kind === 'known' && detail.vision.value;
}

export function VisionControl({ detail }: { readonly detail: ModelDetail }) {
  const i18n = useI18n();
  const { t } = i18n;
  const capable = detail.row.capabilities.includes('vision');
  // A model that cannot read images has its switch off, whatever the engine says: that is a fact of the model.
  const reading = capable ? detail.vision : known(false);
  const reason = visionReason(detail, i18n);
  const off = !capable || reason !== null || detail.apply.busy || detail.baseline === null;
  // A reader the engine does not say anything about has no switch: a switch is "on" or "off".
  const state = reading.kind === 'known' ? null : detail.baseline === null ? DASH : t('modelDetail.vision.unknown');
  return (
    <div id={controlId('vision')} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-1">
      <div className="min-w-0">
        <h4 className={HEADING}>
          {t('modelDetail.vision.title')}
          {SPACE}
          <span className="font-normal text-fg-3">{t('modelDetail.vision.term')}</span>
        </h4>
      </div>
      {reading.kind === 'known' ? (
        <Switch
          ariaLabel={t('modelDetail.vision.title')}
          checked={capable && reading.value}
          disabled={off}
          onCheckedChange={detail.setVision}
          className="row-span-2"
        />
      ) : null}
      <p className="m-0 min-w-0 text-xs text-fg-3">{state ?? reason ?? t('modelDetail.vision.description')}</p>
    </div>
  );
}

/** The thinking the engine takes as a level for the requests that name none (it says so under the choices). */
function LevelNote({ detail }: { readonly detail: ModelDetail }) {
  const { t } = useI18n();
  return thinkingIsLevel(detail.gated) ? <p className="mt-2.5 mb-0 text-xs text-fg-3">{t('modelDetail.thinking.levelNote')}</p> : null;
}

export function ThinkingControl({ detail }: { readonly detail: ModelDetail }) {
  const i18n = useI18n();
  const { t } = i18n;
  // A row registered from a download carries no capability words, and its file says in its chat
  // template whether the model thinks: the file's answer makes the choice capable too, and only a
  // file that states no template leaves the row's capabilities to decide alone. A row with no
  // capability words whose file says nothing (a .ninfer file, a model folder) is not known not to
  // think: NInfer's Qwen3 thinks by default, and its page said "does not think" (WIN-248).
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
    const words = !capable ? t('modelDetail.thinking.notCapable') : detail.baseline === null ? DASH : t('modelDetail.thinking.unknown');
    return (
      <div id={controlId('thinking')}>
        <Head title={title} />
        <p className="m-0 text-xs text-fg-3">{words}</p>
      </div>
    );
  }
  const offers = THINKING_IDS.map((id) => ({ id, offer: thinkingOffer(detail.gated, id) }));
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
        options={offers.map(({ id, offer }) => ({ value: id, label: thinkingName(i18n, id), disabled: !offer.ok }))}
        onValueChange={(value) => {
          if (isThinking(value)) detail.setThinking(value);
        }}
      />
      {chosen === null || !capable ? null : <p className="mt-2.5 mb-0 text-xs text-fg-3">{t(`modelDetail.thinking.${chosen}Helper`)}</p>}
      {capable ? <LevelNote detail={detail} /> : null}
      {reason === null ? null : <Note className="mt-2.5">{reason}</Note>}
    </div>
  );
}
