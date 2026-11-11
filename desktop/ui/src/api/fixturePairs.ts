// What the fixture says of the recommended model and engine pairs (`pairs.ts`): the lists the library
// would write for a few machines, chosen by the address with `?pairs=`. FIXTURE-ONLY: nothing here is
// in the production bundle. The window computes no recommendation, so neither does the fixture: each
// list below is the library's own answer for its machine, worked out by hand over the shipped
// candidates with the judge, the speed estimate and the ranking of the brief (T-09Z3), and written as
// the Rust types write them, so that the fixture also exercises the schema.
//
//   card32    a 32 GB card with 64 GB of system memory, nothing measured (the default: the card of the fixture PC); `card24` is its old name
//   card8     an 8 GB card with 32 GB: the experts of a large model stay in system memory, a dense one runs on the processor
//   nocard    no graphics card read, 16 GB of system memory: every model runs on the processor
//   none      no card and 5 GB: nothing on the list fits, for want of memory
//   disk      the 32 GB card, with 1.2 GB of disk space left: nothing fits, for want of disk space
//   measured  card32, with one speed measured on the same rig (this card memory and system memory), on another build of the engine
//   strata    card32, with a pair of an engine that needs the model prepared first (set up by hand), and a second engine in the by-engine lists
//   off       a build whose library has no recommendation at all
import { NO_PAIRS, PairRecommendationSchema, type PairRecommendation } from './pairs';
import type { ProductSnapshot } from './types';

export const PAIR_SCENARIOS = ['card32', 'card8', 'nocard', 'none', 'disk', 'measured', 'strata', 'off'] as const;
export type PairScenario = (typeof PAIR_SCENARIOS)[number];

/** The scenario the address asks for with `?pairs=`; a missing or unknown value is `card32`; `card24` stays as the old name of it. */
export function pairScenario(search: string): PairScenario {
  const asked = new URLSearchParams(search).get('pairs');
  if (asked === 'card24') return 'card32';
  return PAIR_SCENARIOS.find((name) => name === asked) ?? 'card32';
}

const GIB = 1024 ** 3;
/** The default context a candidate offers (32K), and the line rate the download time is worked out at. */
const CONTEXT = 32768;
const REFERENCE_MBIT = 100;
/** The 1 GiB the download keeps free beside the file (`SPACE_MARGIN_BYTES`). */
const DISK_MARGIN = GIB;

// --- the candidates -------------------------------------------------------------------------------------

type Quality = 'basic' | 'good' | 'strong' | 'very_strong';
type Purpose = 'general' | 'coding';

interface Candidate {
  readonly label: string;
  readonly repo: string;
  readonly file: string;
  readonly quant: string;
  readonly size: number;
  readonly quality: Quality;
  readonly purposes: readonly Purpose[];
  readonly summary: string;
  readonly summaryDe: string;
  /** The smallest card and the system memory it fits in at its smallest memory, in MiB. */
  readonly needsCard: number;
  readonly needsRam: number;
}

/** The shipped candidates (`pairs/candidates.toml`): the hub's own figures, public. */
const CANDIDATES: Readonly<Record<string, Candidate>> = {
  'qwen3-0.6b': {
    label: 'Qwen3 0.6B',
    repo: 'Qwen/Qwen3-0.6B-GGUF',
    file: 'Qwen3-0.6B-Q8_0.gguf',
    quant: 'Q8_0',
    size: 639446688,
    quality: 'basic',
    purposes: ['general'],
    summary: 'A very small model for short answers and simple tasks.',
    summaryDe: 'Ein sehr kleines Modell für kurze Antworten und einfache Aufgaben.',
    needsCard: 4129,
    needsRam: 6177,
  },
  'qwen3-1.7b': {
    label: 'Qwen3 1.7B',
    repo: 'Qwen/Qwen3-1.7B-GGUF',
    file: 'Qwen3-1.7B-Q8_0.gguf',
    quant: 'Q8_0',
    size: 1834426016,
    quality: 'basic',
    purposes: ['general'],
    summary: 'A small model for quick questions on modest hardware.',
    summaryDe: 'Ein kleines Modell für schnelle Fragen auf bescheidener Hardware.',
    needsCard: 5269,
    needsRam: 7317,
  },
  'qwen3-4b': {
    label: 'Qwen3 4B',
    repo: 'Qwen/Qwen3-4B-GGUF',
    file: 'Qwen3-4B-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 2497280256,
    quality: 'good',
    purposes: ['general', 'coding'],
    summary: 'A compact all-rounder for chat, writing and simple code.',
    summaryDe: 'Ein kompakter Allrounder für Chat, Texte und einfachen Code.',
    needsCard: 6605,
    needsRam: 8653,
  },
  'qwen3-8b': {
    label: 'Qwen3 8B',
    repo: 'Qwen/Qwen3-8B-GGUF',
    file: 'Qwen3-8B-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 5027783488,
    quality: 'good',
    purposes: ['general', 'coding'],
    summary: 'A capable all-rounder for chat, writing and code.',
    summaryDe: 'Ein fähiger Allrounder für Chat, Texte und Code.',
    needsCard: 9018,
    needsRam: 11066,
  },
  'qwen3-14b': {
    label: 'Qwen3 14B',
    repo: 'Qwen/Qwen3-14B-GGUF',
    file: 'Qwen3-14B-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 9001752960,
    quality: 'strong',
    purposes: ['general', 'coding'],
    summary: 'A strong mid-sized model for demanding chat and code.',
    summaryDe: 'Ein starkes mittelgroßes Modell für anspruchsvolle Gespräche und Code.',
    needsCard: 12936,
    needsRam: 14984,
  },
  'qwen3-32b': {
    label: 'Qwen3 32B',
    repo: 'Qwen/Qwen3-32B-GGUF',
    file: 'Qwen3-32B-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 19762149024,
    quality: 'very_strong',
    purposes: ['general', 'coding'],
    summary: 'A large model with the best answers of the list, for cards of 24 GB and more.',
    summaryDe: 'Ein großes Modell mit den besten Antworten der Liste, für Karten ab 24 GB.',
    needsCard: 24471,
    needsRam: 29223,
  },
  'qwen3-30b-a3b-instruct-2507': {
    label: 'Qwen3 30B-A3B Instruct 2507',
    repo: 'unsloth/Qwen3-30B-A3B-Instruct-2507-GGUF',
    file: 'Qwen3-30B-A3B-Instruct-2507-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 18556686752,
    quality: 'strong',
    purposes: ['general'],
    summary: 'A large model that wakes only part of itself for each word, so it answers fast.',
    summaryDe: 'Ein großes Modell, das pro Wort nur einen Teil von sich nutzt und deshalb schnell antwortet.',
    needsCard: 21880,
    needsRam: 25985,
  },
  'qwen3-coder-30b-a3b': {
    label: 'Qwen3 Coder 30B-A3B',
    repo: 'unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF',
    file: 'Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 18556689568,
    quality: 'strong',
    purposes: ['coding'],
    summary: 'A large model made for code, fast because it wakes only part of itself for each word.',
    summaryDe: 'Ein großes Modell für Code, schnell, weil es pro Wort nur einen Teil von sich nutzt.',
    needsCard: 21880,
    needsRam: 25985,
  },
  'qwen3.5-4b': {
    label: 'Qwen3.5 4B',
    repo: 'unsloth/Qwen3.5-4B-GGUF',
    file: 'Qwen3.5-4B-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 2740937888,
    quality: 'good',
    purposes: ['general', 'coding'],
    summary: 'A compact model for chat, writing and simple code; small enough for a PC without a graphics card.',
    summaryDe: 'Ein kompaktes Modell für Chat, Texte und einfachen Code; klein genug für einen PC ohne Grafikkarte.',
    needsCard: 6709,
    needsRam: 8757,
  },
  'qwen3.5-2b': {
    label: 'Qwen3.5 2B',
    repo: 'unsloth/Qwen3.5-2B-GGUF',
    file: 'Qwen3.5-2B-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 1280835840,
    quality: 'basic',
    purposes: ['general'],
    summary: 'A small model for simple chat and short texts that runs on almost any PC, even without a graphics card.',
    summaryDe: 'Ein kleines Modell für einfachen Chat und kurze Texte, das auf fast jedem PC läuft, auch ohne Grafikkarte.',
    needsCard: 4677,
    needsRam: 6725,
  },
  'qwen3.5-9b': {
    label: 'Qwen3.5 9B',
    repo: 'unsloth/Qwen3.5-9B-GGUF',
    file: 'Qwen3.5-9B-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 5680522464,
    quality: 'good',
    purposes: ['general', 'coding'],
    summary: 'A capable all-rounder for chat, writing and code that fits an 8 GB graphics card.',
    summaryDe: 'Ein fähiger Allrounder für Chat, Texte und Code, der auf eine Grafikkarte mit 8 GB passt.',
    needsCard: 9513,
    needsRam: 11561,
  },
  'qwen3.6-35b-a3b-iq4-xs': {
    label: 'Qwen3.6 35B-A3B',
    repo: 'unsloth/Qwen3.6-35B-A3B-GGUF',
    file: 'Qwen3.6-35B-A3B-UD-IQ4_XS.gguf',
    quant: 'UD-IQ4_XS',
    size: 17730509792,
    quality: 'strong',
    purposes: ['general', 'coding'],
    summary: 'The same mixture-of-experts model in a smaller 4-bit file, for PCs with 32 GB of memory and no graphics card.',
    summaryDe: 'Dasselbe Mixture-of-Experts-Modell in einer kleineren 4-Bit-Datei, für PCs mit 32 GB Speicher und ohne Grafikkarte.',
    needsCard: 20903,
    needsRam: 24763,
  },
  'gpt-oss-20b': {
    label: 'gpt-oss 20B',
    repo: 'ggml-org/gpt-oss-20b-GGUF',
    file: 'gpt-oss-20b-MXFP4.gguf',
    quant: 'MXFP4',
    size: 12109566624,
    quality: 'strong',
    purposes: ['general', 'coding'],
    summary: 'An open model of medium size that thinks before it answers.',
    summaryDe: 'Ein offenes Modell mittlerer Größe, das vor der Antwort nachdenkt.',
    needsCard: 15004,
    needsRam: 17274,
  },
  'gpt-oss-120b': {
    label: 'gpt-oss 120B',
    repo: 'ggml-org/gpt-oss-120b-GGUF',
    file: 'gpt-oss-120b-MXFP4.gguf',
    quant: 'MXFP4',
    size: 63387346208,
    quality: 'very_strong',
    purposes: ['general', 'coding'],
    summary: 'A very large open model for workstations with a lot of memory.',
    summaryDe: 'Ein sehr großes offenes Modell für Workstations mit viel Speicher.',
    needsCard: 67278,
    needsRam: 82733,
  },
  'mistral-small-3.2-24b': {
    label: 'Mistral Small 3.2 24B',
    repo: 'bartowski/mistralai_Mistral-Small-3.2-24B-Instruct-2506-GGUF',
    file: 'mistralai_Mistral-Small-3.2-24B-Instruct-2506-Q4_K_M.gguf',
    quant: 'Q4_K_M',
    size: 14333915264,
    quality: 'strong',
    purposes: ['general'],
    summary: 'A well-rounded model of medium size for chat and writing.',
    summaryDe: 'Ein ausgewogenes Modell mittlerer Größe für Chat und Texte.',
    needsCard: 18130,
    needsRam: 21297,
  },
};

// --- the rows of a list -----------------------------------------------------------------------------------

type Role = 'recommended' | 'balanced' | 'better_answers' | 'faster' | 'longer_memory' | 'smaller_download' | 'also_good' | 'older_model' | 'manual_setup';
type Kind = 'card' | 'experts_in_memory' | 'processor';
type Class = 'fast' | 'smooth' | 'slow';

/** One measured figure: another build than the one the product installs, on the rig of the card32 machine (a basis of measured needs that). */
const MEASURED = {
  kind: 'measured',
  tokens_per_second: 118.4,
  build: 'b11200',
  build_differs: true,
  measured_on: '2026-10-30',
  vram_mib: 32768,
  gpu_count: 1,
  ram_mib: 65536,
} as const;

interface Row {
  readonly id: string;
  readonly role: Role;
  readonly kind: Kind;
  /** The memory (context) the pair runs with; below 32K the judge lowered it. */
  readonly context: number;
  /** What stands on the card and in system memory, in MiB. */
  readonly card: number | null;
  readonly ram: number | null;
  readonly speed: Class | typeof MEASURED;
}

const row = (id: string, role: Role, kind: Kind, context: number, card: number | null, ram: number | null, speed: Class | typeof MEASURED): Row => ({
  id,
  role,
  kind,
  context,
  card,
  ram,
  speed,
});

/** The lead word of a top pair (`PairLead`); the nocard top is `best_but_slow`: a slow answer on a multi-fit list. */
type Lead = 'best_balance' | 'best_but_slow' | 'only_fit';

/** The pair as the Rust types write it: `Pair` of `src/product/pairs/types.rs`. */
function wirePair(entry: Row, top: boolean, lead: Lead) {
  const fact = CANDIDATES[entry.id];
  if (fact === undefined) throw new Error(`the fixture has no candidate ${entry.id}`);
  return {
    id: entry.id,
    label: fact.label,
    summary: fact.summary,
    summary_de: fact.summaryDe,
    role: entry.role,
    backend: 'llama-cpp',
    engine_installed: null,
    engine_route: { kind: 'automatic' },
    repo: fact.repo,
    file: fact.file,
    quant: fact.quant,
    licence: 'apache-2.0',
    size_bytes: fact.size,
    already_here: null,
    quality: fact.quality,
    purposes: fact.purposes,
    placement: {
      kind: entry.kind,
      context: entry.context,
      ...(entry.context < CONTEXT ? { lowered_from: CONTEXT } : {}),
      card_mib: entry.card,
      ram_mib: entry.ram,
      ...(entry.kind === 'processor' ? { gpu_layers: 0 } : {}),
    },
    speed: typeof entry.speed === 'string' ? { kind: 'estimated', class: entry.speed } : entry.speed,
    download_bytes: fact.size,
    download_seconds: Math.ceil((fact.size * 8) / (REFERENCE_MBIT * 1_000_000)),
    reference_mbit: REFERENCE_MBIT,
    setup: { kind: 'one_button' },
    ...(top ? { lead } : {}),
    needs_card_mib: fact.needsCard,
    needs_ram_mib: fact.needsRam,
    basis: typeof entry.speed === 'string' ? 'estimated' : 'measured',
  };
}

/** A pair of an engine that needs the model prepared first: listed, not judged (the owner's own candidate, invented here). */
function manualPair() {
  return {
    id: 'example-moe-strata',
    label: 'Example MoE',
    summary: 'A model of the machine’s own candidates, for an engine that needs it prepared first.',
    summary_de: 'Ein Modell aus den eigenen Kandidaten dieses PCs, für eine Engine, die es erst vorbereitet braucht.',
    role: 'manual_setup',
    backend: 'strata',
    engine_installed: null,
    engine_route: { kind: 'automatic' },
    repo: 'acme-labs/example-moe',
    file: 'example-moe-q4',
    quant: 'Q4',
    licence: 'apache-2.0',
    size_bytes: null,
    already_here: null,
    quality: 'strong',
    purposes: ['general', 'coding'],
    placement: null,
    speed: null,
    download_bytes: 0,
    download_seconds: 0,
    reference_mbit: REFERENCE_MBIT,
    setup: { kind: 'manual', because: 'needs_prepared_model' },
    needs_card_mib: null,
    needs_ram_mib: null,
    basis: 'estimated',
  };
}

interface Listing {
  readonly purpose: Purpose;
  readonly rows: readonly Row[];
  readonly tooBig: number;
  readonly tooSlow?: number;
  readonly diskShort?: number;
  readonly nothing?: object;
  /** The row after the top that is listed as set up by hand. */
  readonly manual?: boolean;
  readonly lead?: Lead;
  /** The list also has lists by engine, with a second engine. */
  readonly byEngine?: boolean;
}

/** The by-engine lists with a second engine: the rows of the list under llama-cpp, two other models under vllm. */
function wireByEngine(rows: readonly Row[], lead: Lead) {
  const [top, ...alternatives] = rows;
  if (top === undefined) return [];
  const first = row('qwen3.5-2b', 'recommended', 'card', CONTEXT, 6725, null, 'fast');
  const second = row('qwen3.5-9b', 'smaller_download', 'card', CONTEXT, 11561, null, 'fast');
  const onVllm = (entry: Row, isTop: boolean) => ({ ...wirePair(entry, isTop, lead), backend: 'vllm' });
  return [
    { backend: 'llama-cpp', top: wirePair(top, true, lead), alternatives: alternatives.map((entry) => wirePair(entry, false, lead)) },
    { backend: 'vllm', top: onVllm(first, true), alternatives: [{ ...onVllm(second, false), cautions: [{ kind: 'commit_tight', needs_mib: 78533, free_mib: 79462 }] }] },
  ];
}

function wireList(listing: Listing) {
  const [top, ...alternatives] = listing.rows;
  const lead = listing.lead ?? 'best_balance';
  return {
    purpose: listing.purpose,
    top: top === undefined ? null : wirePair(top, true, lead),
    alternatives: alternatives.map((entry) => wirePair(entry, false, lead)),
    manual: listing.manual === true ? [manualPair()] : [],
    ...(listing.byEngine === true ? { by_engine: wireByEngine(listing.rows, lead) } : {}),
    left_out: { too_big: listing.tooBig, too_slow: listing.tooSlow ?? 0, disk_short: listing.diskShort ?? 0, engine_unavailable: 0 },
    ...(listing.nothing === undefined ? {} : { nothing: listing.nothing }),
  };
}

// --- the machines ----------------------------------------------------------------------------------------

const CARD = { judged_on: { kind: 'card' } } as const;
const NO_CARD = { judged_on: { kind: 'processor', because: 'no_card' } } as const;

/** 32 GB card, 64 GB of system memory (the llama.cpp candidates; the figures are the library's for the 24 GB card, which the bar only places on a larger scale): the model the design shows first, then one alternative per role. */
function card32(measured: boolean, manual: boolean) {
  const top = (id: string): Row => row(id, 'recommended', 'card', CONTEXT, 15132, null, measured && id === 'gpt-oss-20b' ? MEASURED : 'fast');
  const shared = [
    row('qwen3.5-4b', 'smaller_download', 'card', CONTEXT, 8757, null, 'fast'),
    row('qwen3.6-35b-a3b-iq4-xs', 'also_good', 'card', CONTEXT, 21517, null, 'fast'),
  ];
  const general = [...shared, row('mistral-small-3.2-24b', 'also_good', 'card', CONTEXT, 20837, null, 'fast')];
  const coding = [...shared, row('qwen3.5-9b', 'also_good', 'card', CONTEXT, 11561, null, 'fast')];
  return {
    basis: measured ? 'measured' : 'estimated',
    machine: { ...CARD, card_mib: 32 * 1024, cards: 1, ram_mib: 64 * 1024, free_disk_bytes: 500 * GIB },
    lists: [
      wireList({ purpose: 'general', rows: [top('gpt-oss-20b'), ...general], tooBig: 1, manual, byEngine: manual }),
      wireList({ purpose: 'coding', rows: [top('gpt-oss-20b'), ...coding], tooBig: 1, manual }),
    ],
  };
}

/** 8 GB card, 32 GB: the large model runs with its experts in system memory, and one dense model runs on the processor. */
function card8() {
  const alternatives = [
    row('qwen3-4b', 'faster', 'card', 16384, 6733, null, 'fast'),
    row('qwen3-8b', 'smaller_download', 'processor', CONTEXT, null, 10426, 'slow'),
    row('gpt-oss-20b', 'also_good', 'experts_in_memory', CONTEXT, 5412, 9719, 'smooth'),
  ];
  return {
    basis: 'estimated',
    machine: { ...CARD, card_mib: 8 * 1024, cards: 1, ram_mib: 32 * 1024, free_disk_bytes: 200 * GIB },
    lists: [
      wireList({
        purpose: 'general',
        rows: [row('qwen3-30b-a3b-instruct-2507', 'recommended', 'experts_in_memory', CONTEXT, 6071, 16745, 'fast'), ...alternatives],
        tooBig: 1,
        tooSlow: 2,
      }),
      wireList({
        purpose: 'coding',
        rows: [row('qwen3-coder-30b-a3b', 'recommended', 'experts_in_memory', CONTEXT, 6071, 16745, 'fast'), ...alternatives],
        tooBig: 1,
        tooSlow: 1,
      }),
    ],
  };
}

/** No graphics card read, 16 GB of system memory: everything runs on the processor, and the top
 *  of each list answers slowly: its lead says so (`best_but_slow`, the Rust `pick`). */
function nocard() {
  return {
    basis: 'estimated',
    machine: { ...NO_CARD, card_mib: null, cards: 0, ram_mib: 16 * 1024, free_disk_bytes: 200 * GIB },
    lists: [
      wireList({
        purpose: 'general',
        rows: [
          row('qwen3.5-4b', 'recommended', 'processor', CONTEXT, null, 7733, 'slow'),
          row('qwen3.5-2b', 'faster', 'processor', CONTEXT, null, 3781, 'smooth'),
          row('qwen3.5-9b', 'also_good', 'processor', CONTEXT, null, 10537, 'slow'),
        ],
        tooBig: 7,
        lead: 'best_but_slow',
      }),
      wireList({
        purpose: 'coding',
        rows: [
          row('qwen3.5-4b', 'recommended', 'processor', CONTEXT, null, 7733, 'slow'),
          row('qwen3.5-9b', 'also_good', 'processor', CONTEXT, null, 10537, 'slow'),
        ],
        tooBig: 6,
        lead: 'best_but_slow',
      }),
    ],
  };
}

/** No card and 5 GB of system memory: not even the smallest model fits. */
function none() {
  const small = (label: string, needs: number) => ({ because: 'too_small', label, pool: 'system', needs_mib: needs, have_mib: 1024 });
  return {
    basis: 'estimated',
    machine: { ...NO_CARD, card_mib: null, cards: 0, ram_mib: 5 * 1024, free_disk_bytes: 200 * GIB },
    lists: [
      wireList({ purpose: 'general', rows: [], tooBig: 10, nothing: small('Qwen3 0.6B', 2081) }),
      wireList({ purpose: 'coding', rows: [], tooBig: 7, nothing: small('Qwen3 4B', 4557) }),
    ],
  };
}

/** The 32 GB card with 1.2 GB of disk space left: every pair that fits the memory needs more. */
function disk() {
  const free = Math.round(1.2 * GIB);
  const short = (label: string, size: number) => ({ because: 'disk_short', label, needed_bytes: size + DISK_MARGIN, free_bytes: free });
  return {
    basis: 'estimated',
    machine: { ...CARD, card_mib: 32 * 1024, cards: 1, ram_mib: 64 * 1024, free_disk_bytes: free },
    lists: [
      wireList({ purpose: 'general', rows: [], tooBig: 1, diskShort: 9, nothing: short('Qwen3 30B-A3B Instruct 2507', 18556686752) }),
      wireList({ purpose: 'coding', rows: [], tooBig: 1, diskShort: 6, nothing: short('Qwen3 Coder 30B-A3B', 18556689568) }),
    ],
  };
}

/** The lists of a scenario as the Rust types write them. */
export function fixturePairsWire(name: PairScenario): unknown {
  switch (name) {
    case 'card8':
      return card8();
    case 'nocard':
      return nocard();
    case 'none':
      return none();
    case 'disk':
      return disk();
    case 'measured':
      return card32(true, false);
    case 'strata':
      return card32(false, true);
    case 'off':
      return NO_PAIRS;
    case 'card32':
      return card32(false, false);
  }
}

const READ = new Map<PairScenario, PairRecommendation>();

/** The recommendation of a scenario, read with the schema the window reads the real one with. */
export function fixturePairs(name: PairScenario): PairRecommendation {
  const known = READ.get(name);
  if (known !== undefined) return known;
  const read = PairRecommendationSchema.parse(fixturePairsWire(name));
  READ.set(name, read);
  return read;
}

/**
 * The snapshot as the library of that machine would report it: the lists of the scenario, and for
 * each pair the registered version of its engine when the snapshot has the engine in a catalog that is there.
 * The fixture applies it to every snapshot it hands out, as the service does on every one, so an engine
 * installed or adopted in the page shows on the next read.
 */
export function withPairs(product: ProductSnapshot, search: string): ProductSnapshot {
  const recommendation = fixturePairs(pairScenario(search));
  const present = product.catalog_state.state === 'present';
  const installed = (backend: string): string | null => (present ? (product.runtimes.find((runtime) => runtime.backend === backend)?.version ?? null) : null);
  const withEngine = <T extends { readonly backend: string }>(pair: T) => ({ ...pair, engine_installed: installed(pair.backend) });
  return {
    ...product,
    pairs: {
      ...recommendation,
      lists: recommendation.lists.map((list) => ({
        ...list,
        top: list.top === null ? null : withEngine(list.top),
        alternatives: list.alternatives.map(withEngine),
        by_engine: list.by_engine?.map((entry) => ({ ...entry, top: withEngine(entry.top), alternatives: entry.alternatives.map(withEngine) })),
        manual: list.manual.map(withEngine),
      })),
    },
  };
}
