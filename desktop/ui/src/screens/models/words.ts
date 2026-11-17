// The words of a model row: every sentence and number of the Models screen is put together here,
// from the catalog (`i18n`) and the served figures, so that a component holds none and a test can
// read the English and the German of a row without drawing it. The archived card's line and the
// lines of the archive dialog live here for the same reason: the dialog draws what these say.
import { shownQuant } from '../../lib/quant';
import type { LiveState } from '../../app/liveState';
import type { FitTone } from '../../components/state/FitLabel';
import type { GlyphName } from '../../components/state/glyphs';
import type { I18n, MessageKey } from '../../i18n';
import { FIT_SCALE_GB, GPU_MARK_GB } from '../../components/domain/memory';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { tokenSize } from '../../lib/tokens';
import type { ModelRow } from '../../api';
import type { ArchivePlan, KeptFile, PlanFile } from './archive';
import { planBytes } from './archive';
import { cardFaultOf, faultSentence } from './fault';
import type { ModelItem } from './items';
import type { ModelFile } from './remove';
import { MIN_DECODE_TOKENS, MIN_SESSIONS, measurable, measuredOf } from './measured';
import { speedWords } from '../wizard/pairWords';
import { rowEngineName } from '../engines/words';
import { dateTimeFormat } from '../../lib/intl';
import { BYTES_PER_GIB, gbText, placementText } from '../../lib/size';

/** The fit verdict in words, with the tone that draws it. */
export interface Verdict {
  readonly tone: FitTone;
  readonly label: string;
  /** The full words behind a short label (the commit caution), for the tooltip. */
  readonly detail?: string;
}

const TONE: Readonly<Record<ModelItem['fit']['kind'], FitTone>> = {
  gpu: 'good',
  system: 'half',
  'too-big': 'no',
  'engine-missing': 'missing',
  'not-here': 'idle',
  damaged: 'no',
  remote: 'idle',
  unknown: 'idle',
};

/** The engine's name as the row shows it. */
export function engineOf(item: ModelItem, i18n: I18n): string {
  return rowEngineName(i18n, item.row);
}

/** The commit warning in whole GB, the need rounded up and the free part down, so the words never look better than the figures; the wizard's caution says the same. */
export function commitTightWords(i18n: I18n, needsMib: number, freeMib: number): string {
  return i18n.t('wizard.recommend.caution.commitTight', {
    needs: i18n.format.number(Math.ceil(needsMib / 1024)),
    free: i18n.format.number(Math.floor(freeMib / 1024)),
  });
}

/**
 * The fit verdict in words. `figures` says a placed launch by where it stands (`placementText`:
 * "29,9 GB Grafikkarte · 46,8 GB Arbeitsspeicher") in place of "Nutzt auch Arbeitsspeicher": the
 * card, whose other figure is the size of the file, says the placement visibly and not only in
 * its bar's label.
 */
export function verdictOf(item: ModelItem, i18n: I18n, figures = false): Verdict {
  const { fit } = item;
  const words = fit.kind === 'gpu' || fit.kind === 'system' ? i18n.t(fit.kind === 'gpu' ? 'models.fit.gpu' : 'models.fit.system') : null;
  const shown = words !== null && figures && fit.placed;
  const placement = shown ? placementText(i18n, fit.gpuGb, fit.ramGb) : words;
  if (fit.commitTight && placement !== null) {
    // The daemon marks it only where the page file has a fixed size and is too small: the placement
    // stays, the wizard's short lead follows it, and the figures and the remedy are the tooltip. The
    // figures of the card leave no room for the lead on its two lines: the warning sign stays, and
    // the lead goes to the tooltip with the rest.
    const lead = i18n.t('wizard.recommend.caution.lead');
    const why = `${commitTightWords(i18n, fit.commitTight.needsMib, fit.commitTight.freeMib)} ${i18n.t('wizard.recommend.caution.help')}`;
    return shown ? { tone: 'tight', label: placement, detail: `${lead} ${why}` } : { tone: 'tight', label: `${placement} · ${lead}`, detail: why };
  }
  if (fit.reserveShort && placement !== null) {
    // The verdict and its tone stay; the notice (figures only) is added to the one line, and the
    // commit caution above has precedence. Beside the card's figures it is the tooltip.
    const notice = i18n.t('models.fit.reserveShort', {
      stated: i18n.format.number(fit.reserveShort.statedMib),
      floor: i18n.format.number(fit.reserveShort.floorMib),
    });
    return shown ? { tone: TONE[fit.kind], label: placement, detail: notice } : { tone: TONE[fit.kind], label: `${placement} · ${notice}` };
  }
  const tone = TONE[fit.kind];
  switch (fit.kind) {
    case 'gpu':
      return { tone, label: placement ?? i18n.t('models.fit.gpu') };
    case 'system':
      return { tone, label: placement ?? i18n.t('models.fit.system') };
    case 'too-big':
      return { tone, label: fit.overGb === null ? i18n.t('models.fit.noFit') : i18n.t('models.fit.tooBig', { over: gbText(i18n, fit.overGb) }) };
    case 'engine-missing':
      return { tone, label: i18n.t('models.fit.engineMissing', { engine: engineOf(item, i18n) }) };
    case 'not-here':
      return { tone, label: i18n.t('models.fit.notHere') };
    case 'damaged':
      return { tone, label: damagedWords(item, i18n) };
    case 'remote':
      return { tone, label: i18n.t('models.fit.remote') };
    case 'unknown':
      return { tone, label: i18n.t('models.fit.unknown') };
  }
}

/** What the bar reads out: the numbers behind it, or why there is no split to read. */
export function barLabel(item: ModelItem, i18n: I18n): string {
  const { fit } = item;
  if (fit.placed && fit.doesNotFit && fit.overGb !== null) {
    return i18n.t('models.bar.over', { gpu: gbText(i18n, fit.gpuGb), over: gbText(i18n, fit.overGb) });
  }
  if (fit.placed) return placementText(i18n, fit.gpuGb, fit.ramGb);
  if (fit.sizeBytes !== null) return i18n.t('models.bar.loose', { size: bytesText(fit.sizeBytes, i18n) });
  return i18n.t('models.bar.none');
}

/** A size on disk: gigabytes from one gigabyte up (`21.4 GB`, `100 GB`), the plain unit below. */
export function bytesText(bytes: number, i18n: I18n): string {
  return bytes >= BYTES_PER_GIB ? gbText(i18n, bytes / BYTES_PER_GIB) : i18n.format.bytes(bytes);
}

/** The words of the removal's box: the one model file, or all parts of a split model, with their size when it is known. */
export function deleteFileText(file: ModelFile, i18n: I18n): string {
  if (file.bytes === null) {
    return file.parts > 1 ? i18n.t('models.remove.deletePartsUnknown', { count: file.parts }) : i18n.t('models.remove.deleteFileUnknown');
  }
  const size = bytesText(file.bytes, i18n);
  return file.parts > 1 ? i18n.t('models.remove.deleteParts', { count: file.parts, size }) : i18n.t('models.remove.deleteFile', { size });
}

/** The size on disk, or `undefined` where the daemon does not say (the weights are not here). */
export function sizeText(item: ModelItem, i18n: I18n): string | undefined {
  const bytes = item.fit.sizeBytes ?? item.row.artifact_bytes ?? item.download?.job.total_bytes ?? null;
  return bytes === null ? undefined : bytesText(bytes, i18n);
}

/**
 * The size on disk as the card says it, named as the file's: beside the placement's figures a bare
 * "78,0 GB" read as memory the model takes. `undefined` as {@link sizeText}.
 */
export function fileSizeText(item: ModelItem, i18n: I18n): string | undefined {
  const size = sizeText(item, i18n);
  return size === undefined ? undefined : i18n.t('models.fileSize', { size });
}

/** `256K` for 262,144 tokens and `1M` for 1,048,576: the context the way people say it. */
export function contextText(tokens: number, i18n: I18n): string {
  if (tokens <= 0) return '';
  return tokenSize(i18n.format, tokens, { thousand: i18n.t('unit.thousand'), million: i18n.t('unit.million') });
}

/** The characters that join a quant to the name in a file's name (`Qwen3.5-2B-Q4_K_M`). */
const QUANT_JOINS = ['-', '_', '.', ' '];

/**
 * The name the simple mode's card shows. A row the window named after its file (`Qwen3.5-2B-Q4_K_M`:
 * the file's name without its extension, the name `register_model` is sent for a file the person
 * chose) loses the quant at its end, which the simple card does not show: `Qwen3.5-2B`. A name a
 * person gave, or the library's (`Qwen3.5 2B`), is shown as it is.
 */
export function plainNameOf(item: ModelItem): string {
  const { row } = item;
  const last = row.file.split(/[\\/]/).pop() ?? '';
  const dot = last.lastIndexOf('.');
  const stem = dot > 0 ? last.slice(0, dot) : last;
  const quant = row.quant.trim();
  if (row.display_name !== stem || quant === '' || quant === 'unspecified') return item.name;
  const name = item.name;
  const cut = name.length - quant.length - 1;
  if (cut <= 0 || name.slice(cut + 1).toLowerCase() !== quant.toLowerCase() || !QUANT_JOINS.includes(name.charAt(cut))) return name;
  return name.slice(0, cut);
}

/** The default model's tag, or `undefined`: the list shows it beside the name, the card at the head of its tags. */
export function defaultTagOf(item: ModelItem, i18n: I18n): string | undefined {
  return item.isDefault ? i18n.t('models.tag.default') : undefined;
}

/**
 * Quant, MoE, vision and the engine; an engine that is not installed is the dashed tag. `plain` (the
 * simple mode's card) leaves the quant and the MoE tag out: they are for the expert, who reads them.
 */
export function tagsOf(item: ModelItem, i18n: I18n, plain = false): readonly (string | { readonly label: string; readonly missing: true })[] {
  const { row } = item;
  const tags: (string | { readonly label: string; readonly missing: true })[] = [];
  if (!plain && shownQuant(row) !== '') tags.push(shownQuant(row));
  if (!plain && (row.traits.includes('moe') || row.architecture === 'moe')) {
    tags.push(
      row.active_parameters_b === null
        ? i18n.t('models.tag.moe')
        : i18n.t('models.tag.moeActive', { active: i18n.format.number(row.active_parameters_b) }),
    );
  }
  if (row.vision === true) tags.push(i18n.t('models.tag.vision'));
  const engine = engineOf(item, i18n);
  if (engine !== '') tags.push(row.availability === 'backend-missing' ? { label: engine, missing: true } : engine);
  return tags;
}

/** A card's tags: the default model's first, then the row's own. */
export function cardTagsOf(item: ModelItem, i18n: I18n, plain = false): ReturnType<typeof tagsOf> {
  const mark = defaultTagOf(item, i18n);
  return mark === undefined ? tagsOf(item, i18n, plain) : [mark, ...tagsOf(item, i18n, plain)];
}

/** A speed in tokens per second the way a person reads it: whole from ten up (`3,635`), a tenth below (`8,4`). */
function speedText(tps: number, i18n: I18n): string {
  return tps >= 10 ? i18n.format.number(Math.round(tps)) : i18n.format.number(tps, 1);
}

/** The recommendation's speed of the row's model in words: the recommendation's own short form (`speedWords`), one wording for one figure. */
function referenceWords(item: ModelItem, i18n: I18n): string | null {
  const reference = item.reference ?? null;
  if (reference === null) return null;
  const { speed, basis } = reference;
  // A class says its basis ("Fast · estimated"): alone, the word read as a cut-off line.
  return speedWords(i18n, speed, speed.kind !== 'estimated', basis);
}

/** The quiet line under a model, and the words behind it (its tooltip). */
export interface MeasuredLine {
  /** The whole line, with the sessions behind the averages: what a card draws. */
  readonly text: string;
  /** The line without the sessions: what a list row has room for, under its verdict. */
  readonly brief: string;
  readonly hint: string;
}

/**
 * What this PC measured of the row, in one line: `⌀ 173 t/s decode · 3,635 t/s prompt · 26 sessions`
 * (the German `⌀ 173 t/s Antwort · 3.635 t/s Prompt · 26 Sitzungen`), the averages over every session
 * of the model, or `Not measured yet`. A row whose backend exposes no speed measurements, and an
 * archived card, have no line: nothing will ever be measured of them, or it is no model to judge.
 * `plain` (the simple mode's card) says only the decode speed in a sentence, and nothing when it is not known.
 */
export function measuredLineOf(item: ModelItem, i18n: I18n, plain = false): MeasuredLine | undefined {
  if (item.archived || !measurable(item.row)) return undefined;
  const hint = i18n.t('models.measured.hint');
  // A history of a few short answers is not this PC's speed (and 96 t/s of one 88-token
  // answer beside a measurement of 117.7): below the recommendation's own rule for this PC's use,
  // the card says the recommendation's figure with its basis.
  const measured = measuredOf(item.row);
  const decode = measured?.decode ?? null;
  if (plain && decode !== null) {
    const sentence = i18n.t('models.measured.plain', { rate: speedText(decode, i18n) });
    return { text: sentence, brief: sentence, hint };
  }
  if (measured === null || decode === null) {
    const reference = referenceWords(item, i18n);
    if (reference !== null) {
      const why = i18n.t('models.measured.referenceHint', { sessions: MIN_SESSIONS, tokens: i18n.format.number(MIN_DECODE_TOKENS) });
      return { text: reference, brief: reference, hint: why };
    }
  }
  if (plain) return undefined;
  if (measured === null) {
    const none = i18n.t('models.measured.none');
    return { text: none, brief: none, hint };
  }
  const speeds = [
    measured.decode === null ? null : i18n.t('models.measured.decode', { rate: speedText(measured.decode, i18n) }),
    measured.prompt === null ? null : i18n.t('models.measured.prompt', { rate: speedText(measured.prompt, i18n) }),
  ];
  const sessions = measured.sessions > 0 ? i18n.tn('models.measured.sessions', measured.sessions) : null;
  return {
    text: i18n.t('models.measured.line', { figures: parts(...speeds, sessions) }),
    brief: i18n.t('models.measured.line', { figures: parts(...speeds) }),
    hint,
  };
}

/** What a card's action is: a state it is in, or something to press. */
export type RowAction =
  | { readonly kind: 'state'; readonly glyph: GlyphName; readonly label: MessageKey; readonly progress?: number }
  | { readonly kind: 'load'; readonly label: 'load' | 'switch' | 'retry'; readonly blocked: boolean }
  /** The engine to set up is the row's own (`engineOf`), named where the button is drawn. */
  | { readonly kind: 'set-up' }
  /** A Strata row without its pack: "Finish setup" prepares it (`finishSetup`). */
  | { readonly kind: 'finish' }
  /** A row that cannot start as it is set up, with its ways out (`fault.ts`). */
  | { readonly kind: 'fault' }
  | { readonly kind: 'none' };

const BUSY_KINDS: readonly LiveState['kind'][] = ['ready', 'loading', 'restoring', 'sleeping'];

/** The one action of a row, from where it stands. */
export function actionOf(item: ModelItem, live: LiveState): RowAction {
  // An archived card cannot start: no Load / Switch; its way back is in its menu.
  if (item.archived) return { kind: 'none' };
  if (item.live !== null && item.live.kind !== 'failed') return { kind: 'state', glyph: item.live.glyph, label: item.live.label };
  if (item.approval) return { kind: 'state', glyph: 'ready', label: 'models.approval' };
  if (item.download !== null) {
    const progress = item.download.percent;
    return { kind: 'state', glyph: 'dl', label: 'models.download.label', ...(progress === null ? {} : { progress }) };
  }
  switch (item.fit.kind) {
    case 'engine-missing':
      return { kind: 'set-up' };
    case 'damaged':
      return damagedAction(item);
    case 'not-here':
    case 'remote':
      return { kind: 'none' };
    // A verdict refuses nothing: the daemon's `does_not_fit` also covers the preflight's warning case, so the
    // switch goes ahead and the memory preflight (the modal) decides.
    default: {
      if (item.live?.kind === 'failed') return { kind: 'load', label: 'retry', blocked: false };
      const another = live.model !== null && BUSY_KINDS.includes(live.kind);
      return { kind: 'load', label: another ? 'switch' : 'load', blocked: false };
    }
  }
}

/** The action of a card that cannot start: "Finish setup" for a pack, the ways out of a file Strata does not run or a folder that lacks a file. */
function damagedAction(item: ModelItem): RowAction {
  const fault = cardFaultOf(item.fit.fault ?? null, item.fit.faultDetail);
  if (fault?.kind === 'prepare') return { kind: 'finish' };
  return fault?.kind === 'strata' || fault?.kind === 'member' ? { kind: 'fault' } : { kind: 'none' };
}

/**
 * Why a card cannot start, in words: a file that is no whole model, a model its engine must have
 * prepared first (Strata's pack), a file Strata does not run, or a folder that lacks a file (Edge0,
 * vLLM), each with the ways out the card's buttons offer (`ModelItem::faultWays`, `fault.ts`).
 */
function damagedWords(item: ModelItem, i18n: I18n): string {
  const fault = cardFaultOf(item.fit.fault ?? null, item.fit.faultDetail) ?? { kind: 'file' as const };
  return faultSentence(fault, engineOf(item, i18n), i18n, item.faultWays ?? []);
}

/** The state of a row in words, for assistive technology. */
export function stateWords(item: ModelItem, i18n: I18n): string {
  if (item.live !== null) return i18n.dynamic(item.live.label);
  if (item.download !== null) return i18n.t('models.download.label');
  if (item.fit.kind === 'damaged') return damagedWords(item, i18n);
  return i18n.dynamic(item.fit.kind === 'not-here' ? 'models.fit.notHere' : 'state.stopped');
}

/** The scale of every bar, for the legend. */
export const SCALE = { max: FIT_SCALE_GB, mark: GPU_MARK_GB } as const;

// --- the archive: the line of an archived card, and the lines of the dialog -----------------------

/** The parts of a line, joined the way this screen joins a line: ` · `. */
function parts(...pieces: readonly (string | null)[]): string {
  return pieces.filter((piece) => piece !== null && piece !== '').join(`${SPACE}${MIDDLE_DOT}${SPACE}`);
}

/**
 * The date an archive names (`archived_at`, UTC RFC 3339) in the UI language: `Nov 4, 2026` in
 * English, `4. Nov. 2026` in German. A word that is not a timestamp is shown as it stands — the
 * catalog wrote it, and the window does not invent a date for it.
 */
export function archivedDate(at: string, locale: string): string {
  const stamp = Date.parse(at);
  return Number.isNaN(stamp) ? at : dateTimeFormat(locale, { dateStyle: 'medium' }).format(new Date(stamp));
}

/** The line of an archived card, from its served row: when its data went and what that freed. */
export function archivedWords(row: ModelRow, i18n: I18n): string {
  const at = row.archived_at ?? '';
  if (at === '') return i18n.t('models.archived.tag');
  const date = archivedDate(at, i18n.locale);
  const freed = row.freed_bytes;
  // Nothing freed (the file was already gone, or another card still uses it): the date alone.
  return freed === null || freed === 0
    ? i18n.t('models.archived.lineNoSize', { date })
    : i18n.t('models.archived.line', { date, size: bytesText(freed, i18n) });
}

/** The line of an archived card, of the row on a Models screen item. */
export function archivedLine(item: ModelItem, i18n: I18n): string {
  return archivedWords(item.row, i18n);
}

/** One file of the plan, as the dialog lists it: its name and its size, when the catalog says one; a work folder says what it is. */
function fileText(file: PlanFile | KeptFile, i18n: I18n): string {
  const prepared = 'prepared' in file && file.prepared === true ? i18n.t('models.archive.prepared') : null;
  return parts(file.path, file.bytes === null ? null : bytesText(file.bytes, i18n), prepared);
}

/** The dialog's sentence: what the archive deletes — the model's files, only the prepared ones, or nothing. */
export function planBody(plan: ArchivePlan): 'models.archive.body' | 'models.archive.bodyPrepared' | 'models.archive.bodyKeeps' {
  if (plan.delete.length === 0) return 'models.archive.bodyKeeps';
  return plan.delete.every((file) => file.prepared === true) ? 'models.archive.bodyPrepared' : 'models.archive.body';
}

/** The words of one kept file: why it stays, and the cards that use it (D1). */
function keptText(kept: KeptFile, i18n: I18n): string {
  const why =
    kept.why === 'shared'
      ? i18n.t('models.archive.keptShared', { cards: i18n.format.list(kept.cards) })
      : i18n.t(kept.why === 'outside' ? 'models.archive.keptOutside' : 'models.archive.keptGone');
  return parts(fileText(kept, i18n), why);
}

/** The dialog's lines of what the archive deletes. */
export function planLines(plan: ArchivePlan, i18n: I18n): readonly string[] {
  return plan.delete.map((file) => fileText(file, i18n));
}

/** The dialog's lines of what the archive leaves where it is, each with its reason. */
export function keepLines(plan: ArchivePlan, i18n: I18n): readonly string[] {
  return plan.keep.map((kept) => keptText(kept, i18n));
}

/** The dialog's summary line: how many files go and what that frees, or that nothing is freed. */
export function planSummary(plan: ArchivePlan, i18n: I18n): string {
  const bytes = planBytes(plan);
  if (plan.delete.length === 0 || bytes === null || bytes === 0) return i18n.t('models.archive.nothingFreed');
  return i18n.tn('models.archive.total', plan.delete.length, { size: bytesText(bytes, i18n) });
}

/**
 * The sentence under "Deleted" when the plan deletes nothing, said by the **reason** the plan keeps
 * the file: the file is gone, another card uses it, or it lies outside the model folder. The plan has
 * one file per row (the daemon's size of the row's artifact), so one reason answers for it.
 */
export function planNothing(plan: ArchivePlan, i18n: I18n): string {
  const why = plan.keep.length > 0 ? plan.keep[0]?.why : undefined;
  if (why === 'shared') return i18n.t('models.archive.nothingShared');
  if (why === 'outside') return i18n.t('models.archive.nothingOutside');
  return i18n.t('models.archive.nothing');
}
