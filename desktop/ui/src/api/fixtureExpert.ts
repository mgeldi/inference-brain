// What the fixture does for the Expert view of a model page: the typed profile of a row with every
// knob an engine declares, the raw arguments a row carries and what they hold, the effective command
// with the overridden pieces struck, the ladder, the warnings of the rules that read the model file,
// and the facts behind the options (`expert.ts`). FIXTURE-ONLY: nothing here is in the production
// bundle (the dist audit finds no trace of it), and nothing in it computes what the library would.
// The rows' knobs, flags and words are a small table of llama.cpp's, enough for the screen's states
// to be drawn and tested; the truth of a real row is the shell's answer (`desktop::preview`). The
// words of a warning (R-02, R-10) are the library's, not a paraphrase: `wire/warnings.json` is what
// the real preview writes for them and `warningsWire.test.ts` holds this file to it.
//
// Four fixture-only switches: `?profile=full` gives the scenario's model a complete typed profile
// (the screen's mockup), `?expert=off` is a daemon that cannot preview unsaved raw arguments or
// give the facts of the file (the page then says what it cannot tell), and `?facts=sparse` is a
// library that can tell little: no other build with the TurboQuant types, a smaller model whose
// tokenizer it cannot compare, and an engine with no n-gram speculation. `?engine=strata` (or
// `strata-bare`) makes the scenario's model a Strata row, with the picture reader and a thinking
// level in its arguments (or with neither); see `fixtureStrata.ts`.
import type { ExpertApi, KvTypeFact, OptionFact, ProfileFacts } from './expert';
import { RAW_ARGS, profileValue } from './fixtureModelDetail';
import type { ArgvDiff, ArgSpan, IdentityChange, KnobEdit, KnobGate, KnobState, PlanWarning, PrecedenceRow, ProfilePreview } from './preview';
import { engineCeiling, engineKnobs, engineModeOf, withEngineCatalog, type FixtureEngine } from './fixtureEngine';
import { strataKnobs, strataModeOf, withStrataCatalog, type StrataMode } from './fixtureStrata';
import { ROPE_KNOBS, withGroup } from './fixtureRope';
import { reachModeOf, reachPreview, withReachCatalog, type ReachKind } from './fixtureReach';
import type { Dashboard, ModelRow, ProductSnapshot } from './types';
import type { StagedReader } from './vision';

type Table = Readonly<Record<string, unknown>>;

function isTable(value: unknown): value is Table {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

// --- the switches ------------------------------------------------------------------------------

export interface ExpertOptions {
  /** The scenario's model has a complete typed profile. */
  readonly full: boolean;
  /** The daemon previews unsaved raw arguments and gives the facts. */
  readonly sliceOn: boolean;
  /** The daemon prices the options of the model page: absent is on, `?costs=off` is a shell of an older build. */
  readonly costsOn?: boolean;
  /** The facts are the sparse ones: locks the library words as unknown, unsupported or without a build to name. */
  readonly sparse?: boolean;
  /** The scenario's model is a Strata row: with its arguments set, or bare. `null` leaves it what the scenario says. */
  readonly strata?: StrataMode | null;
  /** The scenario's model is a row of another engine (`?engine=vllm`, `ninfer`, `freetoken`, `polystrata`, `edge0`, `basalt`): the library's own knobs of that engine. */
  readonly engine?: FixtureEngine | null;
  /** The scenario's model reaches further than its file's 256K, or says what it does not (`?reach=offered|native|unlisted|hand`, `fixtureReach.ts`). */
  readonly reach?: ReachKind | null;
  /** Who vouches for the extension the page asks for (`?basis=`). */
  readonly basis?: string | null;
}

export function expertOptions(search: string): ExpertOptions {
  const query = new URLSearchParams(search);
  return {
    full: query.get('profile') === 'full',
    sliceOn: query.get('expert') !== 'off',
    costsOn: query.get('costs') !== 'off',
    sparse: query.get('facts') === 'sparse',
    strata: strataModeOf(search),
    engine: engineModeOf(search),
    reach: reachModeOf(search),
    basis: query.get('basis'),
  };
}

// --- the table of llama.cpp's knobs -------------------------------------------------------------

export interface Known {
  readonly name: string;
  readonly knob: string;
  readonly takes: string;
  /** The fields of the engine's knob that write this place; the name when it has one of its own. */
  readonly fields?: readonly string[];
  /** The words of the command for the profile's words (`off` is the effort `none`). */
  readonly words?: Readonly<Record<string, string>>;
  /** A flag that stands alone: it reads `on` where the row states it. */
  readonly standing?: boolean;
  /** A raw argument that states it holds the knob, as the library gates it, though the profile states nothing (llama.cpp's fixture rows are lifted by an edit). */
  readonly held?: boolean;
  /** The library's sentence for a knob that has no typed form. */
  readonly reason?: string;
  /** The same refusal as data: the code the window words (`lift::LiftError::refusal`), and the names its words fill. */
  readonly refusal?: { readonly code: string; readonly field?: string | null; readonly option?: string | null };
  /** The memory bounds the figure, below it or within it: a typed figure above the bound is lowered to it and follows the memory. */
  readonly bound?: 'below' | 'within';
  /** The options that state it on a command line, the typed one first. */
  readonly flags: readonly string[];
  /** The first occurrence counts (the context), not the last. */
  readonly first?: boolean;
}

const LLAMA: readonly Known[] = [
  { name: 'context_per_slot', knob: 'slots', takes: 'a whole number', flags: ['-c', '--ctx-size'], first: true },
  { name: 'slots', knob: 'slots', takes: 'a whole number of at least 1', flags: ['-np', '--parallel'] },
  { name: 'slot_policy', knob: 'slots', takes: '`split_evenly`, `shared_pool` or `replicated`', flags: [] },
  { name: 'placement.mode', knob: 'placement', takes: '`fit` or `manual`', flags: ['-fit', '--fit'] },
  { name: 'placement.gpu_layers', knob: 'placement', takes: 'a whole number, `auto` or `all`', flags: ['-ngl', '--gpu-layers', '--n-gpu-layers'] },
  { name: 'placement.moe_experts_in_ram', knob: 'placement', takes: 'a whole number or `all`', flags: ['--n-cpu-moe', '-ncmoe'] },
  { name: 'placement.offload_rules', knob: 'placement', takes: 'any text', flags: ['-ot', '--override-tensor'] },
  { name: 'kv.k', knob: 'kv', takes: 'any text', flags: ['-ctk', '--cache-type-k'] },
  { name: 'kv.v', knob: 'kv', takes: 'any text', flags: ['-ctv', '--cache-type-v'] },
  { name: 'speculative.mode', knob: 'speculative', takes: '`off`, `mtp`, `draft`, `ngram` or the backend’s own word', flags: ['--spec-type'] },
  { name: 'speculative.depth', knob: 'speculative', takes: 'a whole number', flags: ['--spec-draft-n-max', '--draft-max'] },
  { name: 'speculative.model', knob: 'speculative', takes: 'a path', flags: ['-md', '--model-draft'] },
  { name: 'reasoning.mode', knob: 'reasoning', takes: '`auto`, `on`, `off` or the backend’s own word', flags: ['--reasoning', '-rea'] },
  { name: 'reasoning.budget', knob: 'reasoning', takes: 'a count, `unlimited` or the backend’s own value', flags: ['--reasoning-budget'] },
  { name: 'sampling.preset', knob: 'sampling', takes: 'the name of a set of values', flags: [] },
  { name: 'sampling.temperature', knob: 'sampling', takes: 'a decimal number from 0 to 2', flags: ['--temp'] },
  { name: 'sampling.top_p', knob: 'sampling', takes: 'a decimal number from 0 to 1', flags: ['--top-p'] },
  { name: 'sampling.top_k', knob: 'sampling', takes: 'a whole number', flags: ['--top-k'] },
  { name: 'sampling.min_p', knob: 'sampling', takes: 'a decimal number from 0 to 1', flags: ['--min-p'] },
  { name: 'vision.projector', knob: 'vision', takes: '`auto` or `off`', flags: [] },
  ...ROPE_KNOBS,
];

/** What an engine of another family declares: one cache type, the slots, one sampling value. */
const OTHER: readonly Known[] = [
  { name: 'context_per_slot', knob: 'slots', takes: 'a whole number', flags: ['--max-model-len'], first: true },
  { name: 'slots', knob: 'slots', takes: 'a whole number of at least 1', flags: ['--max-num-seqs'] },
  { name: 'kv', knob: 'kv', takes: 'any text', flags: ['--kv-cache-dtype'] },
  { name: 'sampling.temperature', knob: 'sampling', takes: 'a decimal number from 0 to 2', flags: ['--temp'] },
];

const RAW_LINK = 'raw-args';
/** The lift's refusal of the rule list: the code the window words, the field its words fill, and the library's own sentence. */
const OFFLOAD_REFUSAL = {
  code: 'order_not_representable',
  field: 'tensor_overrides',
  option: null,
  reason: '`tensor_overrides` cannot be written in the order its options have in `args` (the first rule that matches a tensor decides): edit `args`',
} as const;

/** The word the command line writes for a typed value of a field. */
function written(name: string, value: string, words?: Readonly<Record<string, string>>): string {
  if (words?.[value] !== undefined) return words[value];
  if (name === 'speculative.mode') return { off: 'none', mtp: 'draft-mtp', draft: 'draft-simple', ngram: 'ngram-mod' }[value] ?? value;
  if (name === 'reasoning.budget' && value === 'unlimited') return '-1';
  if (name === 'placement.mode') return value === 'fit' ? 'on' : 'off';
  return value;
}

// --- the catalog the fixture rows carry ---------------------------------------------------------

/** A complete typed profile of a llama.cpp row: the mockup's. */
const FULL_PROFILE: Table = {
  kv: { k: 'q8_0', v: 'q8_0' },
  speculative: { mode: 'mtp', depth: 3 },
  slots: 2,
  slot_policy: 'split_evenly',
  reasoning: { mode: 'on', budget: 8192 },
  sampling: { preset: 'qwen-thinking' },
  vision: { projector: 'auto' },
};

/** The raw arguments of the complete profile: a template switch, and nothing that states a typed setting. */
const FULL_ARGS: readonly string[] = ['--jinja'];

/** The raw arguments the scenario's document shows for its model (the spans no profile put there). */
function rawOfDocument(document: ProfilePreview | null): readonly string[] {
  if (document === null) return [];
  return document.effective_args.filter((span) => span.source === 'raw' && !span.added).flatMap((span) => span.text.split(' '));
}

/**
 * `product` with the raw arguments each row carries (`args`) and, for `?profile=full`, a complete
 * typed profile on the scenario's model. A row of the scenario that already states them is left as it is.
 */
export function withExpertCatalog(product: ProductSnapshot, document: ProfilePreview | null, options: ExpertOptions): ProductSnapshot {
  const models = product.catalog.models.map((row) => {
    if (row.backend !== 'llama-cpp') return row;
    const own = row.key === document?.model;
    const args = 'args' in row.fields ? undefined : (RAW_ARGS[row.key] ?? (own ? (options.full ? FULL_ARGS : rawOfDocument(document)) : undefined));
    const profile = options.full && own && !('profile' in row.fields) ? FULL_PROFILE : undefined;
    if (args === undefined && profile === undefined) return row;
    return {
      ...row,
      fields: { ...row.fields, ...(args === undefined ? {} : { args: [...args] }), ...(profile === undefined ? {} : { profile }) },
    };
  });
  const asked = withStrataCatalog({ ...product, catalog: { ...product.catalog, models } }, document?.model ?? null, options.strata ?? null);
  return withReachCatalog(withEngineCatalog(asked, document?.model ?? null, options.engine ?? null), document?.model ?? null, options.reach ?? null);
}

/** `profile` without the dotted `fields` (a table left empty goes with them). */
function withoutFields(profile: Table, fields: readonly string[]): Table {
  const copy: Record<string, unknown> = { ...profile };
  for (const field of fields) {
    const [head, ...rest] = field.split('.');
    if (head === undefined) continue;
    const node = copy[head];
    if (rest.length === 0) {
      Reflect.deleteProperty(copy, head);
    } else if (isTable(node)) {
      const inner = withoutFields(node, [rest.join('.')]);
      if (Object.keys(inner).length === 0) Reflect.deleteProperty(copy, head);
      else copy[head] = inner;
    }
  }
  return copy;
}

/** The raw arguments the catalog row of `key` states. */
export function savedArgsOf(product: ProductSnapshot, key: string): readonly string[] {
  const args = product.catalog.models.find((row) => row.key === key)?.fields.args;
  return Array.isArray(args) ? args.filter((argument): argument is string => typeof argument === 'string') : [];
}

// --- raw arguments ------------------------------------------------------------------------------

interface Occurrence {
  readonly flag: string;
  readonly value: string | null;
  /** As written: the option and its value. */
  readonly text: string;
}

/** An option with its value, or a lone word, in the order the arguments state them. */
function occurrences(args: readonly string[]): readonly Occurrence[] {
  const found: Occurrence[] = [];
  for (let at = 0; at < args.length; at += 1) {
    const flag = args[at] ?? '';
    const next = args[at + 1];
    const takesValue = flag.startsWith('-') && next !== undefined && !next.startsWith('-');
    found.push({ flag, value: takesValue ? next : null, text: takesValue ? `${flag} ${next}` : flag });
    if (takesValue) at += 1;
  }
  return found;
}

function stated(known: Known, occ: readonly Occurrence[]): Occurrence | undefined {
  const hits = occ.filter((entry) => known.flags.includes(entry.flag));
  return known.first === true ? hits[0] : hits.at(-1);
}

// --- the preview --------------------------------------------------------------------------------

/** What the file of a model says (the facts of the rules that read it). */
interface FileFacts {
  readonly layers: number;
  readonly headSize: number;
  readonly mtpHead: boolean;
  /** Whether the file's chat template asks the model to think (`false`: a template was read, of a model that answers at once). */
  readonly thinks: boolean;
}

const FILES: Readonly<Record<string, FileFacts>> = {
  'aster-35b-a3b': { layers: 48, headSize: 128, mtpHead: true, thinks: true },
  'dune-scout-17b': { layers: 36, headSize: 128, mtpHead: false, thinks: false },
  'gale-code-24b': { layers: 40, headSize: 80, mtpHead: false, thinks: false },
};

const BLOCKS: Readonly<Record<string, number>> = { q8_0: 32, q4_0: 32, q4_1: 32, q5_0: 32, q5_1: 32 };

function warningsOf(key: string, knobs: readonly KnobState[]): PlanWarning[] {
  const file = FILES[key];
  if (file === undefined) return [];
  const value = (name: string): string => knobs.find((knob) => knob.name === name)?.value ?? '';
  const found: PlanWarning[] = [];
  for (const side of ['k', 'v'] as const) {
    const type = value(`kv.${side}`);
    const block = BLOCKS[type];
    if (block !== undefined && file.headSize % block !== 0) {
      found.push({
        rule: 'R-02',
        detail: `head size ${String(file.headSize)} is not a multiple of ${type}'s block of ${String(block)}`,
        why: 'the block of a quantised K/V cache type must divide the attention head size',
      });
      break;
    }
  }
  if (['mtp', 'draft-mtp'].includes(value('speculative.mode')) && !file.mtpHead) {
    found.push({
      rule: 'R-10',
      detail: 'the file states no `nextn_predict_layers` and its tensors hold no `blk.N.nextn.*` head',
      why: 'speculative decoding by MTP runs the MTP head of the weights; a file without one fails at start-up',
    });
  }
  return found;
}

/** The bound the memory puts on the typed figure `value` of `known`, when the figure is above it; `null` when it is not (or the engine bounds nothing). */
function loweredTo(known: Known, value: string | null, memory: number): string | null {
  const figure = Number(value);
  if (known.bound === undefined || value === null || !Number.isInteger(figure) || !Number.isInteger(memory)) return null;
  const ceiling = known.bound === 'below' ? memory - 1 : memory;
  return figure > ceiling && ceiling > 0 ? String(ceiling) : null;
}

/** The knobs an engine declares, as the row's typed profile and the staged edits state them. */
function knobsOf(base: ProfilePreview, declared: readonly Known[], profile: Table, edits: readonly KnobEdit[], llama: boolean): KnobState[] {
  return declared.map((known) => {
    const own = base.knobs.find((knob) => knob.name === known.name);
    const staged = edits.find((edit) => edit.field === known.name)?.value;
    const typed = profileValue(profile, known.name);
    // A named set states the sampling values the row does not state itself, as the library expands it.
    const named = edits.find((edit) => edit.field === 'sampling.preset')?.value ?? profileValue(profile, 'sampling.preset');
    const fromSet = SAMPLING_SETS.find((set) => set.id === named)?.values.find((entry) => `sampling.${entry.name}` === known.name)?.value;
    const typedValue = staged ?? (named === null ? typed : (fromSet ?? typed)) ?? null;
    const lowered = loweredTo(known, typedValue, Number(base.knobs.find((knob) => knob.name === 'context_per_slot')?.value));
    const value = known.name === 'context_per_slot' ? (own?.value ?? null) : lowered ?? (typedValue === null ? null : (known.words?.[typedValue] ?? typedValue));
    const offload = llama && known.name === 'placement.offload_rules' ? OFFLOAD_REFUSAL : null;
    const reason = known.reason ?? offload?.reason ?? null;
    const refusal = known.refusal ?? offload ?? null;
    return {
      name: known.name,
      knob: known.knob,
      fields: [...(known.fields ?? [known.name])],
      value,
      source: value === null ? null : 'row',
      takes: known.takes,
      gate: reason === null
        ? { state: 'editable' }
        : ({ state: 'locked', reason, code: refusal?.code ?? 'other', field: refusal?.field ?? null, option: refusal?.option ?? null, link: RAW_LINK } satisfies KnobGate),
      ...(lowered === null ? {} : { follows_memory: true }),
    };
  });
}

/** What a raw argument does to a knob: it holds a typed value, or it is the only statement. */
function overlaid(knobs: readonly KnobState[], declared: readonly Known[], occ: readonly Occurrence[]): KnobState[] {
  return knobs.map((knob) => {
    const known = declared.find((entry) => entry.name === knob.name);
    const raw = known === undefined ? undefined : stated(known, occ);
    if (raw === undefined) return knob;
    const value = raw.value ?? (known?.standing === true ? 'on' : knob.value);
    if ((knob.source === 'row' || known?.held === true) && knob.gate.state === 'editable') {
      return { ...knob, value, source: 'raw' as const, gate: { state: 'set_by_raw' as const, arg: raw.flag } };
    }
    return { ...knob, value, source: 'raw' as const };
  });
}

/** The raw options no declared knob lists, with their values as written: what the library calls untyped. */
function untypedOf(declared: readonly Known[], occ: readonly Occurrence[]): string[] {
  const listed = new Set(declared.flatMap((known) => known.flags));
  return occ.filter((entry) => !listed.has(entry.flag)).map((entry) => entry.text);
}

function typedSpan(known: Known, value: string, held: boolean, slotsOf: number, row: ModelRow): ArgSpan | null {
  const flag = known.flags[0];
  if (flag === undefined) return null;
  const slots = row.slot_policy === 'split_evenly' ? slotsOf : 1;
  const text = known.name === 'context_per_slot' ? String(Number(value) * slots) : written(known.name, value, known.words);
  return { text: `${flag} ${text}`, source: 'row', struck: held, added: true };
}

/** The command: the file, what the typed profile states (struck where a raw argument states it again), then the raw arguments. */
function specsOf(declared: readonly Known[], occ: readonly Occurrence[], row: ModelRow, typedValues: ReadonlyMap<string, string>): ArgSpan[] {
  const spans: ArgSpan[] = [{ text: `-m ${row.local_path ?? row.file}`, source: 'row', struck: false, added: true }];
  for (const known of declared) {
    const value = typedValues.get(known.name);
    const span = value === undefined ? null : typedSpan(known, value, stated(known, occ) !== undefined, Math.max(1, Number(typedValues.get('slots') ?? row.effective_slots ?? 1)), row);
    if (span !== null) spans.push(span);
  }
  for (const entry of occ) spans.push({ text: entry.text, source: 'raw', struck: false, added: false });
  return spans;
}

function ladderOf(knobs: readonly KnobState[], typedValues: ReadonlyMap<string, string>): PrecedenceRow[] {
  return knobs.flatMap((knob) => {
    if (knob.gate.state !== 'set_by_raw') return [];
    const field = knob.fields[0] ?? knob.name;
    return [
      { knob: knob.knob, field, value: knob.value ?? '', source: 'raw' as const, counts: true, note: null },
      {
        knob: knob.knob,
        field,
        value: typedValues.get(knob.name) ?? '',
        source: 'row' as const,
        counts: false,
        note: 'the raw argument states it too, and it comes later in the command',
      },
    ];
  });
}

/**
 * The one-time change of the arguments a typed edit makes where a raw argument states the same
 * setting: the raw statement moves into the profile. `kept` is what stays of the arguments.
 */
function liftOf(
  args: readonly string[],
  occ: readonly Occurrence[],
  declared: readonly Known[],
  edits: readonly KnobEdit[],
  unset: readonly string[],
): { readonly lift: ArgvDiff | null; readonly identity: IdentityChange | null; readonly kept: readonly Occurrence[] } {
  // An edit of a rope field, or a rope field leaving the row, moves the raw statements of all three.
  const touched = withGroup([...edits.map((edit) => edit.field), ...unset]);
  const lifted = touched.flatMap((field) => {
    const known = declared.find((entry) => entry.name === field);
    const raw = known === undefined ? undefined : stated(known, occ);
    return raw === undefined ? [] : [raw];
  });
  if (lifted.length === 0) return { lift: null, identity: null, kept: occ };
  const kept = occ.filter((entry) => !lifted.includes(entry));
  return {
    lift: { from: [...args], to: kept.flatMap((entry) => entry.text.split(' ')), lifted: lifted.map((entry) => entry.text) },
    identity: {
      profile_id: { from: 'profile-before', to: 'profile-after', changed: true },
      cache_id: { from: 'cache-before', to: 'cache-after', changed: true },
    },
    kept,
  };
}

export interface ExpertInput {
  readonly modelKey: string;
  readonly edits: readonly KnobEdit[];
  /** The raw arguments to judge: the row's own, or the ones being typed. */
  readonly args: readonly string[];
  readonly product: ProductSnapshot;
  readonly dashboard: Dashboard | null;
  /** The Strata row the page asked for, which decides what its engine declares. */
  readonly strata?: StrataMode | null;
  /** The row of another engine the page asked for, which decides what that engine declares. */
  readonly engine?: FixtureEngine | null;
  /** Profile fields that leave the row before the edits are applied (`unset` of the preview request). */
  readonly unset?: readonly string[];
  /** The model the page asked for as one that reaches further than the scenario's (`?reach=`). */
  readonly reach?: ReachKind | null;
  /** Who the page asks the extension to be vouched for by (`?basis=maker|engine|measured`); `null` leaves it to the engine. */
  readonly basis?: string | null;
}

/** `base` (the preview of the Simple view) widened to the whole typed profile, over the raw arguments `args`. */
export function expertPreview(base: ProfilePreview, input: ExpertInput): ProfilePreview {
  const { modelKey, edits, args, product, dashboard } = input;
  const row = dashboard?.models.models.find((candidate) => candidate.key === modelKey);
  if (row === undefined) return base;
  const llama = row.engine_family === 'llama-cpp';
  const asked = input.engine ?? null;
  const declared = llama ? LLAMA : row.engine_family === 'strata' ? strataKnobs(input.strata) : asked === null ? OTHER : engineKnobs(asked);
  const catalog = product.catalog.models.find((candidate) => candidate.key === modelKey);
  const unset = withGroup(input.unset ?? []);
  const profile = withoutFields(isTable(catalog?.fields.profile) ? catalog.fields.profile : {}, unset);
  const occ = occurrences(args);
  const typed = knobsOf(base, declared, profile, edits, llama);
  const typedValues = new Map(typed.flatMap((knob) => (knob.value === null ? [] : [[knob.name, knob.value] as const])));
  const { lift, identity, kept } = liftOf(args, occ, declared, edits, input.unset ?? []);
  const knobs = overlaid(typed, declared, kept);
  const view: ProfilePreview = {
    ...base,
    ...(asked === null ? {} : { max_context: engineCeiling(asked) }),
    knobs,
    effective_args: specsOf(declared, kept, row, typedValues),
    precedence: ladderOf(knobs, typedValues),
    warnings: warningsOf(modelKey, knobs),
    lift_required: lift,
    identity_change: identity,
    untyped_args: untypedOf(declared, kept),
  };
  return reachPreview(view, { kind: input.reach ?? null, basis: input.basis ?? null });
}

// --- the facts and the API slice ----------------------------------------------------------------

const SAMPLING_SETS = [
  { id: 'qwen-thinking', label: 'Qwen recommendation, thinking', values: [{ name: 'temperature', value: '0.6' }, { name: 'top_p', value: '0.95' }, { name: 'top_k', value: '20' }, { name: 'min_p', value: '0' }] },
  { id: 'qwen-coding', label: 'Qwen recommendation, coding', values: [{ name: 'temperature', value: '0.7' }, { name: 'top_p', value: '0.8' }, { name: 'top_k', value: '20' }, { name: 'min_p', value: '0' }] },
  { id: 'qwen-instruct', label: 'Qwen recommendation, instruct', values: [{ name: 'temperature', value: '0.7' }, { name: 'top_p', value: '0.8' }, { name: 'top_k', value: '20' }, { name: 'min_p', value: '0' }] },
] as const;

const KV_TYPES: readonly KvTypeFact[] = [
  { value: 'f16', lock: null },
  { value: 'q8_0', lock: null },
  { value: 'q4_0', lock: null },
  { value: 'turbo3', lock: { code: 'needs_build', build: 'turboquant' } },
];

/** The cache types of the K side of `options`, each once. */
function kvTypesFromOptions(options: readonly OptionFact[]): readonly KvTypeFact[] {
  return options.filter((option) => option.field === 'kv.k').map((option) => ({ value: option.value, lock: option.lock }));
}

/** The options the fixture lists: the cache types on both sides, and the four speculative methods (all open on llama.cpp). */
const OPTIONS: readonly OptionFact[] = [
  ...(['kv.k', 'kv.v'] as const).flatMap((field) => KV_TYPES.map((type) => ({ field, value: type.value, lock: type.lock }))),
  ...(['off', 'mtp', 'draft', 'ngram'] as const).map((value) => ({ field: 'speculative.mode', value, lock: null })),
];

/**
 * The sparse facts: the TurboQuant types in no known build (and one the files of the build cannot say anything of, which
 * stays choosable), an engine with no n-gram method, a draft model nobody can match.
 */
function sparseOptions(): readonly OptionFact[] {
  const cannotTell = (['kv.k', 'kv.v'] as const).map((field): OptionFact => ({ field, value: 'turbo4', lock: { code: 'unknown' } }));
  return [
    ...OPTIONS.map((option): OptionFact => {
      if (option.value === 'turbo3') return { ...option, lock: { code: 'needs_build', build: null } };
      if (option.field === 'speculative.mode' && option.value === 'ngram') return { ...option, lock: { code: 'unsupported' } };
      return option;
    }),
    ...cannotTell,
  ];
}

/** What the daemon would read of the file and the build of `modelKey`. */
export function factsOf(modelKey: string, engine: string, sparse = false): ProfileFacts {
  const file = FILES[modelKey];
  const llama = engine === 'llama-cpp';
  const options = llama ? (sparse ? sparseOptions() : OPTIONS) : [];
  return {
    layers: file?.layers ?? null,
    kvTypes: llama ? kvTypesFromOptions(options) : [],
    options,
    draftModel: sparse ? { code: 'unknown' } : { code: 'no_draft_model' },
    mtpHead: file?.mtpHead ?? null,
    draftLayers: false,
    thinks: file?.thinks ?? null,
    samplingSets: llama ? SAMPLING_SETS : [],
    projector: modelKey === 'aster-35b-a3b' ? { file: 'mmproj-F16.gguf', sizeMib: 922 } : null,
  };
}

/** The slice `IbApi.expert` of the fixture: the preview of unsaved raw arguments and the facts. */
export function expertSlice(read: (modelKey: string, edits: readonly KnobEdit[], args: readonly string[], reader?: StagedReader, unset?: readonly string[]) => ProfilePreview, facts: (modelKey: string) => ProfileFacts): ExpertApi {
  return {
    previewArgs: (modelKey, edits, args, reader, unset) => Promise.resolve(read(modelKey, edits, args, reader, unset)),
    facts: (modelKey) => Promise.resolve(facts(modelKey)),
  };
}
