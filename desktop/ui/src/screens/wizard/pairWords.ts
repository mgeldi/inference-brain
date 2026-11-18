// The words of a recommended pair that are worked out from the library's codes and figures: its role,
// the quality of its answers, the speed, the memory, where it runs, what it costs to download, the
// engine, and the sentences around the list (what it was judged on, what was left out, why nothing
// fits). Every sentence is a catalog key (`wizard.recommend.*`) and every number goes through the
// formatters of the language, so a test reads the English and the German of any state without
// drawing it. A code this build has no words for gives `null`, and the card leaves that line out
// instead of showing a key or a made-up word.
import type { Pair, PairMachine, PurposeList } from '../../api';
import type { NothingFits, PairSpeed, PickBasisId, Placement } from '../../api/pairs';
import { NBSP, type I18n } from '../../i18n';
import { downloadTime } from '../../lib/download';
import { MIDDLE_DOT, SPACE } from '../../lib/symbols';
import { hardwareWords } from '../recipes/words';
import { kText } from '../model-detail/words';
import { bytesText, commitTightWords } from '../models/words';
import { backendName } from './engineWords';
import { shownKind } from './pairs';
import { MIB_PER_GIB, gbFromMib, placementFromMib } from '../../lib/size';

/** Stands for a part of the compact line that the library did not say. */
const MISSING = '–';

/** Gigabytes with one decimal whatever the value, for two figures that stand in one sentence and are compared (`2.0 GB`, `1.0 GB`). */
const gbCompared = (i18n: I18n, mib: number): string => `${i18n.format.number(mib / MIB_PER_GIB, 1)}${NBSP}${i18n.t('unit.gigabyte')}`;

/** The tag of a pair: why it is on the list. */
export function roleWords(i18n: I18n, pair: Pick<Pair, 'role'>): string | null {
  return pair.role === 'unknown' ? null : i18n.dynamic(`wizard.recommend.role.${pair.role}`);
}

/** The licence as a person reads it: `apache-2.0` is "Apache 2.0", `other` is said in words; anything else stays as the library wrote it. */
export function licenceWords(i18n: I18n, id: string): string {
  if (id === 'apache-2.0') return 'Apache 2.0';
  if (id === 'mit') return 'MIT';
  return id === 'other' ? i18n.t('wizard.recommend.licence.other') : id;
}

/** What a pair's recommendation rests on; a basis this build does not know reads as an estimate. */
export function groundWords(i18n: I18n, pair: Pick<Pair, 'basis'>): string {
  return i18n.t(`wizard.recommend.ground.${pair.basis === 'unknown' ? 'estimated' : pair.basis}`);
}

/** How good the answers are, in the curator's four words. */
export function qualityWords(i18n: I18n, pair: Pick<Pair, 'quality'>): string | null {
  return pair.quality === 'unknown' ? null : i18n.dynamic(`wizard.recommend.quality.${pair.quality}`);
}

/**
 * The machine a speed was measured on, in the window's language: the recipes screen's own words for
 * a card count, its memory and the system memory, and "a similar PC" where the measurement does not
 * state them.
 */
function measuredOn(i18n: I18n, speed: Extract<PairSpeed, { kind: 'measured' }>): string {
  const words = hardwareWords({ provenance: { gpu_count: speed.gpu_count, vram_mib: speed.vram_mib, ram_mib: speed.ram_mib, hardware: '' } }, i18n);
  return words === '' ? i18n.t('wizard.recommend.speed.machineUnknown') : words;
}

/**
 * The speed of a pair. A measured figure is the number itself and the machine it was measured on
 * (and the build, when it is not the one the person gets); an estimate is a class marked as an
 * estimate, never a number. The compact line keeps the provenance of measured figures. A figure of a
 * pair whose basis is not `measured` comes from another machine and is only a comparison
 * measurement, so it takes the compact wording whatever the form.
 */
/**
 * The one short form of a measured figure, which the recommendation's compact line and the Models
 * screen's card both say: "measured on the same hardware" where the pair's basis is a
 * measurement of this PC's class, "comparison measurement" where it is not, and the build only when
 * the figure is not for the build the person gets.
 */
function briefMeasured(i18n: I18n, speed: Extract<PairSpeed, { kind: 'measured' }>, rate: string, basis: PickBasisId): string {
  const same = basis === 'measured';
  if (speed.build_differs && speed.build !== '') {
    const build = speed.flavour ? `${speed.build} · ${speed.flavour}` : speed.build;
    return i18n.t(same ? 'wizard.recommend.speed.sameHardwareOtherBuild' : 'wizard.recommend.speed.measuredShortOtherBuild', { rate, build });
  }
  return i18n.t(same ? 'wizard.recommend.speed.sameHardware' : 'wizard.recommend.speed.measuredShort', { rate });
}

export function speedWords(i18n: I18n, speed: PairSpeed | null, short = false, basis: PickBasisId = 'estimated'): string | null {
  if (speed === null || speed.kind === 'unknown') return null;
  if (speed.kind === 'estimated') {
    if (speed.class === 'unknown') return null;
    const name = short ? (`${speed.class}Short` as const) : speed.class;
    return i18n.dynamic(`wizard.recommend.speed.${name}`);
  }
  const rate = i18n.format.rate(speed.tokens_per_second);
  const brief = short || basis !== 'measured';
  if (brief) return briefMeasured(i18n, speed, rate, basis);
  if (speed.flavour && speed.build !== '') {
    const build = `${speed.build} · ${speed.flavour}`;
    return i18n.t('wizard.recommend.speed.measuredOtherBuild', { rate, build, machine: measuredOn(i18n, speed) });
  }
  const machine = measuredOn(i18n, speed);
  return speed.build_differs && speed.build !== ''
    ? i18n.t('wizard.recommend.speed.measuredOtherBuild', { rate, machine, build: speed.build })
    : i18n.t('wizard.recommend.speed.measured', { rate, machine });
}

/**
 * The memory (context) a pair runs with, and the figure it was lowered from when it had to be. `short`
 * is the compact line's form: the memory alone.
 */
export function memoryWords(i18n: I18n, placement: Placement | null, short = false): string | null {
  if (placement === null || placement.context <= 0) return null;
  const tokens = kText(i18n, placement.context);
  return short || placement.lowered_from === null
    ? i18n.t('wizard.recommend.memory.tokens', { tokens })
    : i18n.t('wizard.recommend.memory.lowered', { tokens, from: kText(i18n, placement.lowered_from) });
}

/** Where a pair runs and how much of that memory it takes. */
export function runsOnWords(i18n: I18n, placement: Placement | null, machine: PairMachine | null): string | null {
  if (placement === null) return null;
  const { card_mib: card, ram_mib: ram } = placement;
  switch (shownKind(placement)) {
    case 'card':
      if (card === null) return null;
      return i18n.t('wizard.recommend.runsOn.card', { used: gbFromMib(i18n, card), card: gbFromMib(i18n, machine?.card_mib ?? card) });
    case 'experts_in_memory':
      if (card === null || ram === null) return null;
      return placementFromMib(i18n, card, ram);
    case 'processor':
      if (ram === null) return null;
      return i18n.t('wizard.recommend.runsOn.processor', { used: gbFromMib(i18n, ram), ram: gbFromMib(i18n, machine?.ram_mib ?? ram) });
    default:
      return null;
  }
}

/** What is to download and how long it takes at the reference line rate; nothing when the file is already here. */
export function downloadWords(
  i18n: I18n,
  pair: Pick<Pair, 'already_here' | 'size_bytes' | 'download_bytes' | 'download_seconds' | 'reference_mbit'> & {
    readonly upgrade?: Pair['upgrade'];
    readonly prepare_bytes?: number;
    readonly found_bytes?: number;
    readonly vision?: Pair['vision'];
  },
): string | null {
  // A model that is here and whose setup would still add something (its draft layers) says what that
  // fetches, not the model's size.
  if (pair.upgrade != null) {
    return i18n.t('wizard.recommend.download.upgrade', {
      size: bytesText(pair.download_bytes, i18n),
      time: downloadTime(i18n, pair.download_seconds),
      mbit: pair.reference_mbit,
    });
  }
  // A model that is here has nothing to download, unless its picture reader is on the way (it is in `download_bytes`).
  const readerComes = pair.vision?.on === true && !pair.vision.here && pair.download_bytes > 0;
  if (pair.already_here !== null && !readerComes) return i18n.t('wizard.recommend.download.here');
  if (pair.size_bytes === null) return null;
  const found = pair.found_bytes ?? 0;
  // Part or all of the model's files are already here (fetched before, or by a setup that was
  // interrupted): the setup takes them as they are and says what is left.
  if (found > 0 && pair.download_bytes === 0) return i18n.t('wizard.recommend.download.found');
  if (found > 0) {
    return i18n.t('wizard.recommend.download.partlyFound', {
      size: bytesText(pair.download_bytes, i18n),
      found: bytesText(found, i18n),
      time: downloadTime(i18n, pair.download_seconds),
      mbit: pair.reference_mbit,
    });
  }
  const extra = pair.prepare_bytes ?? 0;
  if (extra > 0) {
    // The draft layers the setup fetches beside the model are in the size and the time, and named.
    return i18n.t('wizard.recommend.download.withDraft', {
      size: bytesText(pair.download_bytes, i18n),
      draft: bytesText(extra, i18n),
      time: downloadTime(i18n, pair.download_seconds),
      mbit: pair.reference_mbit,
    });
  }
  return i18n.t('wizard.recommend.download.size', {
    size: bytesText(pair.download_bytes, i18n),
    time: downloadTime(i18n, pair.download_seconds),
    mbit: pair.reference_mbit,
  });
}

/**
 * What a pair does with images: the setup turns them on (the picture reader is in the download, or is
 * already here), or leaves them off with the cost that says why. A pair that reads no images, and a
 * cost this build has no words for, have no line.
 */
export function imagesWords(i18n: I18n, pair: Pick<Pair, 'vision'>): string | null {
  const { vision } = pair;
  if (vision === null) return null;
  const size = bytesText(vision.bytes, i18n);
  if (vision.on) return vision.here ? i18n.t('wizard.recommend.images.onHere') : i18n.t('wizard.recommend.images.on', { size });
  switch (vision.cost?.kind) {
    case 'lowers_memory':
      return i18n.t('wizard.recommend.images.offMemory', { size, from: kText(i18n, vision.cost.from), to: kText(i18n, vision.cost.to) });
    case 'no_room':
      return i18n.t('wizard.recommend.images.offRoom', { size });
    case 'disk_short':
      return i18n.t('wizard.recommend.images.offDisk', { size });
    case undefined:
      return null;
  }
}

/** The engine and how it gets onto the PC: installed (with its version), or installed by the product itself. */
export function engineWords(i18n: I18n, pair: Pick<Pair, 'backend' | 'engine_installed' | 'engine_route'>): string {
  const engine = backendName(i18n, pair.backend);
  if (pair.engine_installed !== null) {
    return pair.engine_installed === ''
      ? i18n.t('wizard.recommend.engineRoute.installedNoVersion', { engine })
      : i18n.t('wizard.recommend.engineRoute.installed', { engine, version: pair.engine_installed });
  }
  return pair.engine_route.kind === 'automatic' ? i18n.t('wizard.recommend.engineRoute.automatic', { engine }) : engine;
}

/**
 * The size in a list (the compact line of a card that is not chosen, a row of the suggestions): what
 * the model's files weigh, and the draft layers (MTP) the setup fetches beside them named apart, so
 * the list and the chosen card's download (which counts both) do not read as two sizes of one model.
 */
export function pairSizeWords(i18n: I18n, pair: Pick<Pair, 'size_bytes'> & { readonly prepare_bytes?: number }): string {
  if (pair.size_bytes === null) return MISSING;
  const draft = pair.prepare_bytes ?? 0;
  return draft > 0
    ? i18n.t('wizard.recommend.sizeWithDraft', { size: bytesText(pair.size_bytes, i18n), draft: bytesText(draft, i18n) })
    : bytesText(pair.size_bytes, i18n);
}

/** The one line of a pair that is not chosen: answers, speed, memory and size. */
export function compactWords(i18n: I18n, pair: Pair): string {
  return i18n.t('wizard.recommend.compact', {
    quality: qualityWords(i18n, pair) ?? MISSING,
    // The pair's own basis: a figure of other hardware is a comparison, never "the same hardware".
    speed: speedWords(i18n, pair.speed, true, pair.basis) ?? MISSING,
    memory: memoryWords(i18n, pair.placement, true) ?? MISSING,
    size: pairSizeWords(i18n, pair),
  });
}

/**
 * The compact warning of a pair that fits nowhere on this PC, with its figures: the system memory it
 * needs against this PC's when that falls short, else the graphics card's. Whole GB, the need rounded up
 * and what the PC has down, so that the words never look better than the figures.
 */
export function tooBigWords(i18n: I18n, pair: Pick<Pair, 'needs_ram_mib' | 'needs_card_mib'>, machine: PairMachine | null): string {
  const gb = (mib: number, up: boolean): string => `${i18n.format.number(up ? Math.ceil(mib / MIB_PER_GIB) : Math.floor(mib / MIB_PER_GIB), 0)}${NBSP}${i18n.t('unit.gigabyte')}`;
  const ram = machine?.ram_mib ?? null;
  const card = machine?.card_mib ?? null;
  if (pair.needs_ram_mib !== null && ram !== null && pair.needs_ram_mib > ram) {
    return i18n.t('wizard.model.engine.tooBig.ram', { needs: gb(pair.needs_ram_mib, true), has: gb(ram, false) });
  }
  if (pair.needs_card_mib !== null && card !== null && pair.needs_card_mib > card) {
    return i18n.t('wizard.model.engine.tooBig.card', { needs: gb(pair.needs_card_mib, true), has: gb(card, false) });
  }
  return i18n.t('wizard.model.engine.tooBig.memory');
}

/** The warnings of a pair as one text each: whole GB, the need rounded up and the free part down, so that the words never look better than the figures. */
export function cautionWords(i18n: I18n, pair: Pick<Pair, 'cautions'>): readonly string[] {
  return pair.cautions.map((caution) => commitTightWords(i18n, caution.needs_mib, caution.free_mib));
}

/** The sentence under the top pair: why it is the top. */
export function leadWords(i18n: I18n, pair: Pick<Pair, 'lead'>): string | null {
  return pair.lead === null || pair.lead === 'unknown' ? null : i18n.dynamic(`wizard.recommend.why.${pair.lead}`);
}

/** What the speeds of the list rest on. */
export function basisWords(i18n: I18n, basis: 'estimated' | 'measured' | 'unknown'): string {
  return i18n.t(basis === 'measured' ? 'wizard.recommend.basis.measured' : 'wizard.recommend.basis.estimated');
}

/** What the list was judged on, when that is not simply the graphics card: the processor and why, or the largest of several cards. */
export function judgedWords(i18n: I18n, machine: PairMachine | null): string | null {
  if (machine === null) return null;
  const { judged_on: judged } = machine;
  if (judged.kind === 'processor') {
    return i18n.t(judged.because === 'card_memory_unknown' ? 'wizard.recommend.judged.cardMemoryUnknown' : 'wizard.recommend.judged.noCard');
  }
  return judged.kind === 'card' && machine.cards > 1 ? i18n.t('wizard.recommend.judged.largestCard') : null;
}

/** The pairs set aside, one sentence per reason that applies. */
export function leftOutWords(i18n: I18n, list: PurposeList, machine: PairMachine | null): readonly string[] {
  const { too_big: big, disk_short: disk, too_slow: slow, engine_unavailable: engine } = list.left_out;
  const lines: (string | null)[] = [
    big > 0 ? i18n.tn('wizard.recommend.leftOut.tooBig', big) : null,
    disk > 0 && machine?.free_disk_bytes != null ? i18n.tn('wizard.recommend.leftOut.diskShort', disk, { free: bytesText(machine.free_disk_bytes, i18n) }) : null,
    slow > 0 ? i18n.tn('wizard.recommend.leftOut.tooSlow', slow) : null,
    engine > 0 ? i18n.tn('wizard.recommend.leftOut.engineUnavailable', engine) : null,
  ];
  return lines.filter((line): line is string => line !== null);
}

/** Why no pair fits, with the figures; `null` for a cause this build does not know. */
export function nothingWords(i18n: I18n, nothing: NothingFits | null): string | null {
  if (nothing === null) return null;
  switch (nothing.because) {
    case 'memory_unread':
      return i18n.t('wizard.recommend.nothing.memoryUnread');
    case 'no_candidates':
      return i18n.t('wizard.recommend.nothing.noCandidates');
    case 'too_small':
      return i18n.dynamic(nothing.pool === 'card' ? 'wizard.recommend.nothing.tooSmallCard' : 'wizard.recommend.nothing.tooSmallSystem', {
        model: nothing.label,
        needs: gbCompared(i18n, nothing.needs_mib),
        have: gbCompared(i18n, nothing.have_mib),
      });
    case 'disk_short':
      return i18n.t('wizard.recommend.nothing.diskShort', {
        model: nothing.label,
        needed: bytesText(nothing.needed_bytes, i18n),
        free: bytesText(nothing.free_bytes, i18n),
      });
    default:
      return null;
  }
}

/** Why a pair is set up by hand, or `null` for a reason this build does not know. */
export function manualWords(i18n: I18n, pair: Pick<Pair, 'setup' | 'backend'>): string | null {
  if (pair.setup.kind !== 'manual' || pair.setup.because === 'unknown') return null;
  return i18n.dynamic(`wizard.recommend.manual.${pair.setup.because}`, { engine: backendName(i18n, pair.backend) });
}

/** The name of a manual pair with its engine: "Example MoE · Strata". */
export function manualName(i18n: I18n, pair: Pick<Pair, 'label' | 'backend'>): string {
  return `${pair.label}${SPACE}${MIDDLE_DOT}${SPACE}${backendName(i18n, pair.backend)}`;
}
