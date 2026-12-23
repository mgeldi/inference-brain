// The words of the Engines screen that are worked out, not just looked up: a build's shown name, the
// sentence for why it does not work, the line about request figures, a date. Every sentence is a
// catalog key; the daemon's own English is shown only for a word this build has none for.
import type { BuildChoice, ModelRow, RuntimeRegistration } from '../../api';
import type { BuildCompute, EngineFacts } from '../../api/engines';
import { createI18n, type I18n, type MessageKey } from '../../i18n';
import { dateTimeFormat } from '../../lib/intl';
import { MIDDLE_DOT } from '../../lib/symbols';
import { gapReason as reasonOfGap } from '../home/gapReason';
import { FAMILIES, familyOf, type FamilyId, type Health, type Telemetry } from './model';

/** The separator of a short list of facts in one line (`CPU, CUDA`). */
export const COMMA = ', ';

export function familyName(i18n: I18n, id: FamilyId): string {
  return i18n.dynamic(`engines.family.${id}.name`);
}

/** The backends that are a build of another engine and are called by a name of their own. */
const FLAVOURS = ['polystrata'] as const;

/**
 * What a person calls `backend`: the family's name for the family's main backend (`Strata`), and the
 * name of its own for a flavour of it (`PolyStrata`), never the id the catalog writes (`polystrata`).
 */
export function backendName(i18n: I18n, backend: string, family: FamilyId): string {
  if (FAMILIES.find((entry) => entry.id === family)?.backends[0] === backend) return familyName(i18n, family);
  const flavour = FLAVOURS.find((candidate) => candidate === backend);
  return flavour === undefined ? backend : i18n.dynamic(`engines.flavour.${flavour}`);
}

/** The one-line description of an engine family, the same on every system. */
export function familyDesc(i18n: I18n, id: FamilyId): string {
  return i18n.dynamic(`engines.family.${id}.desc`);
}

/**
 * The engine of a model row as a person calls it: the name of its backend kind (`strata` → `Strata`,
 * `llama-cpp` → `llama.cpp`), the one source every screen names an engine from. The daemon serves the
 * catalog's `backend`, which a row the setup writes states as the kind's id; only a kind this build
 * has no name for falls back to that label, or to the engine family.
 */
export function rowEngineName(i18n: I18n, row: Pick<ModelRow, 'backend' | 'backend_kind' | 'engine_family'>): string {
  const family = familyOf(row.backend_kind);
  if (family !== null) return backendName(i18n, row.backend_kind, family.id);
  return engineLabel(i18n, row.backend !== '' ? row.backend : row.engine_family);
}

/** An engine the daemon names in one word (`status.backend`, a process's `backend`): the kind's name when it is a kind's id, else the word itself. */
export function engineLabel(i18n: I18n, word: string): string {
  const family = familyOf(word);
  return family === null ? word : backendName(i18n, word, family.id);
}

function escapeForPattern(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/**
 * The name a build goes by in its group. The product service registers a label like
 * `llama.cpp cpu (b11960)` and an adopted build has the owner's; the group already says the engine
 * and the next line says the version, so both leave the name. What is left is the build's own name
 * (`cpu`, `turboquant`); when nothing is left it is the main line.
 */
export function buildName(runtime: RuntimeRegistration, family: string, i18n: I18n): string {
  // A block of the catalog goes by the name its owner gave it (`ninfer-gsq`): that is what tells two of one engine apart.
  if (runtime.ownership === 'configured') return runtime.label;
  let name = runtime.label;
  if (runtime.version !== '') {
    name = name.replace(new RegExp(`\\(\\s*${escapeForPattern(runtime.version)}\\s*\\)`, 'gi'), ' ');
    name = name.replace(new RegExp(`\\b${escapeForPattern(runtime.version)}\\b`, 'gi'), ' ');
  }
  name = name.replace(new RegExp(`^\\s*${escapeForPattern(family)}\\b`, 'i'), ' ');
  name = name.replace(/\(\s*\)/g, ' ').replace(/\s+/g, ' ').trim();
  if (name === '') return runtime.label.trim().toLowerCase() === family.toLowerCase() ? runtime.label.trim() : i18n.t('engines.build.standard');
  // Only a parenthesised build is left (`(cuda13)` of `Strata 0.1.57 (cuda13)`, the label an install
  // gives): alone it reads as a fragment, so the family's name stands before it, as in the panel's title.
  if (/^\(.*\)$/.test(name)) return `${family} ${name}`;
  return name;
}

/**
 * What the remove dialog and the build's panel call the engine: the group's name, and the entry's own name beside it where
 * that tells the builds of the group apart. A block of the configuration carries the engine's own name
 * as its label (`strata` in the group `Strata`), so the pair would say the engine twice — there the
 * dialog names the engine once.
 */
export function engineTitle(runtime: RuntimeRegistration, family: string, i18n: I18n): string {
  const own = buildName(runtime, family, i18n).trim();
  const group = family.trim();
  if (own.toLowerCase() === group.toLowerCase()) return group;
  // A name that already starts with the group's (`Strata (cuda13)`) is not prefixed a second time.
  return own.toLowerCase().startsWith(`${group.toLowerCase()} `) ? own : `${group} ${own}`.trim();
}

/**
 * What this release pins for `backend`, as the engine facts say it: the version the adopt dialog shows in its
 * empty field. `null` when the facts name none for that engine or the daemon has no facts to give.
 */
export function pinnedVersionOf(facts: EngineFacts | null, backend: string): string | null {
  return facts?.backends.find((entry) => entry.backend === backend)?.pinned_version ?? null;
}

/** The codes of `ModelFormat` (src/product/types.rs), each with its words in `engines.format.<code>`. */
const MODEL_FORMATS = ['gguf', 'hf_directory', 'ninfer_artifact', 'ftw_directory', 'gguf_pack', 'strata_pack', 'gguf_single', 'edge0_folder', 'basalt_pack'] as const;

/** What an engine reads, in the window's language; a code this build has no words for shows as it is. */
export function modelFormatWords(i18n: I18n, code: string): string {
  const known = MODEL_FORMATS.find((candidate) => candidate === code);
  return known === undefined ? code : i18n.dynamic(`engines.format.${known}`);
}

/** The name of a kind of build (`CUDA build`). */
export function buildKindName(i18n: I18n, kind: BuildChoice['kind']): string {
  return i18n.dynamic(`engines.planBuild.kind.${kind}`);
}

/** The name of the build a plan installs (`CUDA build`). */
export function planBuildName(i18n: I18n, build: BuildChoice): string {
  return buildKindName(i18n, build.kind);
}

/** Why a build that runs on the processor does not use the card, as a sentence; `null` when there is nothing to say. */
export function computeWhy(i18n: I18n, compute: BuildCompute | null): string | null {
  if (compute?.on !== 'processor' || compute.why === null) return null;
  return i18n.dynamic(`engines.compute.why.${compute.why}`);
}

/** The label of the button that switches to the build `compute` offers (`Switch to the CUDA build`), or to the one it offers besides (`optional`); `null` when it offers none. */
export function switchLabel(i18n: I18n, compute: BuildCompute | null, which: 'switch' | 'optional' = 'switch'): string | null {
  const offer = compute?.[which] ?? null;
  if (offer === null) return null;
  // A build the registration kept is gone back to, not installed again.
  return i18n.t(offer.kept ? 'engines.action.switchBack' : 'engines.action.switch', { build: buildKindName(i18n, offer.kind) });
}

/** Which build a plan installs and why, as a sentence: the build is named in it. */
export function planBuildWords(i18n: I18n, build: BuildChoice): string {
  return i18n.dynamic(`engines.planBuild.why.${build.why}`);
}

/** Why a build does not work, in the window's language; a word it does not know shows the daemon's sentence. */
export function causeWords(health: Extract<Health, { state: 'broken' }>, i18n: I18n): string {
  if (health.code === 'program_missing') return i18n.t('engines.cause.programMissing', { subject: health.subject });
  if (health.code === 'requirement_missing') return i18n.t('engines.cause.requirementMissing', { subject: health.subject });
  return health.detail === '' ? i18n.t('engines.cause.unknown') : health.detail;
}

/** The row's line about request figures: the reason in a few words, for an engine that gives none. */
export function gapLine(telemetry: Extract<Telemetry, { state: 'gap' }>, i18n: I18n): string {
  return telemetry.code === 'not_read' ? i18n.t('engines.gap.notRead') : i18n.t('engines.gap.unknown');
}

/**
 * The whole reason, for the side panel and the row's tooltip: the start page's sentence for the
 * code (`home/gapReason`, one sentence for both screens), else the daemon's. The row's tooltip
 * showed the daemon's English sentence in the German window.
 */
export function gapReason(telemetry: Extract<Telemetry, { state: 'gap' }>, i18n: I18n): string {
  const words = reasonOfGap(telemetry.code, telemetry.reason, i18n);
  return words === '' ? i18n.t('engines.gap.unknown') : words;
}

/** `Oct 24` in English, `24. Okt.` in German: a day, without the year. */
export function dayText(epochMs: number, locale: string): string {
  return dateTimeFormat(locale, { day: 'numeric', month: 'short' }).format(new Date(epochMs));
}

/** Joins the parts of a secondary line with the middle dot, leaving out what is empty. */
export function dotted(parts: readonly (string | null | false)[]): string {
  return parts.filter((part): part is string => part !== null && part !== false && part !== '').join(` ${MIDDLE_DOT} `);
}

/** The host of a download address, or `null` for text that is not one. */
export function hostOf(url: string): string | null {
  try {
    return new URL(url).host;
  } catch {
    return null;
  }
}

/**
 * The sentences the product writes about an engine (src/product/recipes/notes.rs), each with the key
 * that words it. The English text of the key is the product's sentence, so there is one copy of it.
 */
const NOTES = [
  'engines.note.untested',
  'engines.note.nvidiaCuda13',
  'engines.note.llamaWindowsCuda',
  'engines.note.llamaWindowsRocm',
  'engines.note.vllmWindows',
  'engines.note.freetokenWindows',
  'engines.note.vllmWindowsCuda',
  'engines.note.vllmNotRunOnRtx50',
  'engines.note.freetokenWindowsCuda',
  'engines.note.newerPackages',
  'engines.note.windowsPythonBundled',
  'engines.note.polyWindowsCuda',
  'engines.note.ninferWindowsCuda',
  'engines.note.ninferWindowsModel',
  'engines.note.strataInstaller',
  'engines.note.nvidiaStrata',
  'engines.note.nvidiaStrataWindows',
  'engines.note.strataRuntimeOnly',
  'engines.note.strataDriverNewer',
  'engines.note.strataDriverOlder',
  'engines.note.strataWindowsDriverOlder',
  'engines.note.strataSystem',
  'engines.note.strataDiskNewer',
  'engines.note.strataDiskOlder',
  'engines.note.strataSelfContained',
  'engines.note.polystrataInstaller',
  'engines.note.edge0Requirement',
  'engines.note.edge0RuntimeOnly',
  'engines.note.edge0Installer',
  'engines.note.polyLinux',
  'engines.note.linuxRtxCuda13',
  'engines.note.ninferLinuxRequirement',
  'engines.note.ninferLinuxModel',
  'engines.note.linuxBuildTools',
  'engines.note.ninferLinuxTools',
  'engines.note.linuxBuiltHere',
  'engines.note.edge0LinuxRuntimeOnly',
  'engines.note.pypiDownload',
  'engines.note.ownEnvironment',
  'engines.note.baselineBlackwellOnly',
  'engines.note.baselineLinux',
  'engines.note.baselineWindows',
  'engines.note.baselinePython',
] as const satisfies readonly MessageKey[];

const english = createI18n('en');

/**
 * Whether the product says that an install of this engine builds it on this PC: every engine it builds
 * carries the sentence `LINUX_BUILT_HERE` among its limitations, so the panel needs no list of engines.
 */
export function builtHere(limitations: readonly string[]): boolean {
  return limitations.includes(english.t('engines.note.linuxBuiltHere'));
}

/** `Python 3.10 to 3.13 must be installed on this PC.`: the one sentence that carries the engine's range. */
const PYTHON_RANGE = /^Python (\d+\.\d+) to (\d+\.\d+) must be installed on this PC\.$/;

/**
 * A line of an engine's requirements, limitations or plan in the window's language. The product writes
 * plain English; a line this build knows by its exact text is worded from the catalog, and any other
 * is shown as the product wrote it.
 */
export function noteWords(i18n: I18n, text: string): string {
  const key = NOTES.find((candidate) => english.t(candidate) === text);
  if (key !== undefined) return i18n.t(key);
  const range = PYTHON_RANGE.exec(text);
  return range === null ? text : i18n.t('engines.note.pythonVersion', { from: range[1] ?? '', to: range[2] ?? '' });
}
