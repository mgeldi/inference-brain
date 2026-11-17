// The words of the model page that are put together from numbers: the sizes, the memory, the
// consequence in the bar, the reasons a control is not offered. Every sentence comes from the catalog
// (`i18n`); a component holds none, and a test can read the English and the German of a state
// without drawing it.
import type { I18n } from '../../i18n';
import { MIDDLE_DOT } from '../../lib/symbols';
import type { PresetId, ThinkingId } from './choices';
import type { Offer } from './choices';
import { tokenSize } from '../../lib/tokens';
import { liftSentence } from './liftWords';
import type { Upgrade } from '../recipes/UpgradeAction';
import type { ChangeKind } from './staging';
import type { Restart } from './restart';


/** A context as a "K" figure: 204,800 tokens is `200K`; from a million up it is `1M` (`lib/tokens.ts`). */
export function kText(i18n: I18n, tokens: number): string {
  return tokenSize(i18n.format, tokens);
}

export function presetName(i18n: I18n, id: PresetId): string {
  return i18n.t(`modelDetail.preset.${id}`);
}

/**
 * The line under the chosen preset: what it does to the launch, in the words for a model whose file
 * says `mtpHead` of it. A file that carries the MTP head is told the preset looks ahead with it; a
 * file without one, and a file the library could not read, get the words of the cache alone, which
 * is all such a bundle sets. The page says separately when the file has no head.
 */
export function presetHelper(i18n: I18n, id: PresetId, mtpHead: boolean | null): string {
  return i18n.t(`modelDetail.preset.${id}Helper${mtpHead === true ? '' : 'NoMtp'}`);
}

/**
 * What the page says of a file that has no MTP head (`null` for one that has, or that was not read).
 * A launch that still drafts (`drafts`, Strata's `--spec` without `--mtp`) runs prompt-lookup
 * speculation: the engine guesses the next tokens from text already in the context and checks each
 * guess, so the page says that instead of a bare "no look-ahead". A launch that loads draft layers of
 * its own (`draftLayers`, Strata's complete `--mtp` folder) says that it looks ahead with them: the
 * words follow the line the model starts with. A row whose setup would still add them (`upgrade`) is
 * not short of a head in its file: it says nothing here, and the head of the page says what is missing
 * (`draftLayersNote`).
 */
export function noHeadWords(i18n: I18n, mtpHead: boolean | null, drafts: string | null, draftLayers = false, upgrade = false): string | null {
  const depth = drafts === null ? Number.NaN : Number(drafts);
  if (draftLayers && Number.isInteger(depth) && depth > 0) return i18n.t('modelDetail.preset.mtpLayers', { depth: i18n.format.number(depth) });
  if (upgrade || mtpHead !== false) return null;
  return Number.isInteger(depth) && depth > 0 ? i18n.t('modelDetail.preset.noMtpLookup', { depth: i18n.format.number(depth) }) : i18n.t('modelDetail.preset.noMtp');
}

/**
 * What the head of the page says of a model that runs without draft layers while its setup would add
 * them (`upgrade`, with the action beside it): the draft layers were never set up, or their folder is
 * not complete, and the data cannot tell the two apart, so the words hold for both. `null` for a model
 * that has them, one that does not run (the page cannot know how its next start goes), and one with
 * nothing to add (no MTP for it, or no setup to point to).
 */
export function draftLayersNote(i18n: I18n, running: boolean, draftLayers: boolean, upgrade: Upgrade | null): string | null {
  return upgrade?.draftLayers === true && running && !draftLayers ? i18n.t('modelDetail.head.draftLayersMissing') : null;
}

/** The name of a thinking choice; for an engine with a switch alone, "Thorough" is the switch on. */
export function thinkingName(i18n: I18n, id: ThinkingId, switchOnly = false): string {
  return i18n.t(`modelDetail.thinking.${switchOnly && id === 'thorough' ? 'on' : id}`);
}

const SETTINGS = ['context', 'kv', 'speculative', 'reasoning', 'vision', 'placement'] as const;

/** A profile field as a person calls it: `kv.k` is the memory-cache precision. A field of no known group is its own name. */
export function settingName(i18n: I18n, field: string): string {
  const group = field.split('.')[0] ?? field;
  const known = SETTINGS.find((name) => name === group || (name === 'context' && group === 'context_per_slot'));
  return known === undefined ? field : i18n.t(`modelDetail.setting.${known}`);
}

/** Why a choice is not offered: the window's words for the code of a locked knob (the library's
 * sentence behind a lead for a code it has none for), ours for the other two. */
export function whyNot(i18n: I18n, offer: Offer, kind: 'preset' | 'thinking' | 'context'): string | null {
  if (offer.ok) return null;
  const { why, knob } = offer;
  if (why.kind === 'locked') return liftSentence(i18n, why);
  const setting = settingName(i18n, knob);
  if (why.kind === 'raw') return i18n.t(`modelDetail.${kind}.byRaw`, { arg: why.arg, setting });
  return kind === 'context' ? i18n.t('modelDetail.context.absent') : i18n.t(`modelDetail.${kind}.absent`, { setting });
}

/** The summary of a pending change, one phrase each. */
export interface ChangeWords {
  readonly kind: ChangeKind;
  /** The memory shown from where it was, when it was known. */
  readonly from: string | null;
  readonly to: string;
  readonly preset: PresetId | null;
  readonly thinking: ThinkingId | null;
  readonly vision: boolean | null;
  /** The size of the picture reader that switching images on fetches, when it fetches one (for the `vision` kind). */
  readonly fetch?: string | null;
  /** How many settings of the Expert view changed (for the `expert` kind). */
  readonly count?: number;
  /** The name or the names for apps it changes to (for the `name` and `alias` kinds). */
  readonly value?: string;
}

export function changeText(i18n: I18n, change: ChangeWords): string {
  const { t } = i18n;
  switch (change.kind) {
    case 'context':
      return change.from === null ? t('modelDetail.change.contextTo', { to: change.to }) : t('modelDetail.change.context', { from: change.from, to: change.to });
    case 'preset':
      return change.preset === null ? t('modelDetail.change.presetCustom') : t('modelDetail.change.preset', { name: presetName(i18n, change.preset) });
    case 'vision':
      if (change.vision === false) return t('modelDetail.change.visionOff');
      return change.fetch == null ? t('modelDetail.change.visionOn') : t('modelDetail.change.visionOnFetch', { size: change.fetch });
    case 'thinking':
      return change.thinking === null ? t('modelDetail.change.thinkingCustom') : t('modelDetail.change.thinking', { name: thinkingName(i18n, change.thinking) });
    case 'placement':
      return t('modelDetail.change.placement');
    case 'expert':
      return i18n.tn('modelExpert.change.settings', change.count ?? 0);
    case 'raw':
      return t('modelExpert.change.raw');
    case 'name':
      return t('modelDetail.change.name', { name: change.value ?? '' });
    case 'alias':
      return t('modelDetail.change.alias', { name: change.value ?? '' });
  }
}

/** What an apply costs, from the daemon's own measure of a start. */
export function restartText(i18n: I18n, restart: Restart, savesConversation: boolean): string {
  const { t, format } = i18n;
  const saved = savesConversation && restart.kind !== 'next-start' ? ` ${MIDDLE_DOT} ${t('modelDetail.bar.savedFirst')}` : '';
  switch (restart.kind) {
    case 'next-start':
      return t('modelDetail.bar.nextStart');
    case 'known':
      return `${t('modelDetail.bar.restart', { time: format.duration(restart.ms) })}${saved}`;
    case 'unknown':
      return `${t('modelDetail.bar.restartUnknown')}${saved}`;
  }
}
