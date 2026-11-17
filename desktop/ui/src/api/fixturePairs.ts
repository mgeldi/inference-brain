// What the fixture says of the recommended model and engine pairs (`pairs.ts`): the lists the library
// would write for a few machines, chosen by the address with `?pairs=`. FIXTURE-ONLY: nothing here is
// in the production bundle. The window computes no recommendation, so neither does the fixture: each
// list below is the library's own answer for its machine, worked out by hand over the shipped
// candidates with the judge, the speed estimate and the ranking of the brief, and written as
// the Rust types write them, so that the fixture also exercises the schema.
//
//   card32    the demo PC (the default): one RTX 5090 with 32 GB and about 94 GiB of system memory, the machine of the native
//             run. Swift 1.5 IQ3_S on Strata leads with the speed measured there, llama.cpp keeps a group of its own;
//             the pairs are those of `wire/pairs.json` (the 24 GB case, same ids and figures) and of the native run's
//             recommendation (Swift, gpt-oss 120B); `card24` is its old name
//   card8     an 8 GB card with 32 GB: the experts of a large model stay in system memory, a dense one runs on the processor
//   nocard    no graphics card read, 16 GB of system memory: every model runs on the processor
//   none      no card and 5 GB: nothing on the list fits, for want of memory
//   disk      the 32 GB card, with 1.2 GB of disk space left: nothing fits, for want of disk space
//   measured  card32, with the speed of the top measured on another build of its engine than the one installed
//   strata    card32 with a fixed-size page file and the free Windows commit short (Swift carries the caution: 78592 MiB needed, 75776 MiB free), and a pair of an engine that needs the model prepared first (set up by hand)
//   edge0     card32 with the released Edge0 folder (145B Q3_K) leading: its picture reader (`mmproj-BF16.gguf`, a member of the folder)
//             is in the download and runs on the processor, so it is on on every PC (`?pairvision=here|disk` are the only others)
//   rtx4090   a colleague's PC: an RTX 4090 (24564 MiB) with 47.6 GiB of system memory; Strata leads with Swift 1.5 IQ3_XXS
//             in its low-RAM mode, and gpt-oss 120B and Unsloth's UD-IQ4_XS on Strata fit nowhere (listed under `too_big`),
//             as `tier24_tests` finds them with the shipped candidates
//   off       a build whose library has no recommendation at all
//
// `?upgrade=<model key>` sets the top pair of the first list up as that row, which the library finds set
// up without its draft layers (MTP): the offer "Make it faster" with the 4.9 GB it would still fetch.
// A pair whose model reads images carries its picture reader (about 0.9 GB), turned on as the setup turns it on
// wherever it fits: its bytes are in the download, and in the card's figure where the reader stands on the card
// (llama.cpp; Strata's starts with the first picture and holds nothing between pictures, and Edge0's runs on the
// processor, so both are on everywhere).
// `?pairvision=on|here|memory|room|disk` puts every llama.cpp pair of that kind in one state: on, the reader
// already on this PC, or off for the cost named (Strata's has none to name, Edge0's only the disk).
import { NO_PAIRS, PairRecommendationSchema, type Pair, type PairRecommendation, type PurposeList } from './pairs';
import type { ProductSnapshot } from './types';

export const PAIR_SCENARIOS = ['card32', 'card8', 'nocard', 'none', 'disk', 'measured', 'strata', 'edge0', 'rtx4090', 'off'] as const;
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
const MIB = 1024 ** 2;

/** How long `bytes` take at the reference line rate, in whole seconds, rounded up. */
const secondsOf = (bytes: number): number => Math.ceil((bytes * 8) / (REFERENCE_MBIT * 1_000_000));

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
  /** The engine and the licence of the pair when it is not llama.cpp under Apache-2.0. */
  readonly backend?: string;
  readonly licence?: string;
  /** The picture reader the candidate pins (`[candidate.projector]`), in bytes; none for a text-only model. */
  readonly reader?: number;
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
    needsCard: 5991,
    needsRam: 8039,
    reader: 672_423_616,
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
    needsCard: 4408,
    needsRam: 6456,
    reader: 668_227_264,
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
    needsCard: 8795,
    needsRam: 10843,
    reader: 918_166_080,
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
    needsCard: 20457,
    needsRam: 24206,
    reader: 899_283_680,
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
    reader: 878_054_144,
  },
  // One shipped candidate of Strata (`pairs/candidates.toml`): a prepared pack of two files.
  'strata-swift-1-5-iq3-s': {
    label: 'Swift 1.5 IQ3_S',
    repo: 'ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF',
    file: 'Swift-Qwen3.8-Flash-Next-GSQ-RCO-IQ3_S-00001-of-00002.gguf',
    quant: 'IQ3_S',
    size: 83743737120,
    quality: 'very_strong',
    purposes: ['general', 'coding'],
    summary: 'Swift 1.5 (Qwen3.8 Flash Next, 3-bit): strong answers and code for everyday use; needs a 32 GB card and about 62 GB of RAM.',
    summaryDe: 'Swift 1.5 (Qwen3.8 Flash Next, 3 Bit): starke Antworten und Code für den Alltag; braucht eine Karte mit 32 GB und rund 62 GB RAM.',
    needsCard: 8265,
    needsRam: 63488,
    backend: 'strata',
    licence: 'other',
    reader: 907_543_520,
  },
  // Three more Strata candidates of `pairs/candidates.toml`, with what they need by `judge::needs`.
  'strata-swift-1-5-iq3-xxs': {
    label: 'Swift 1.5 IQ3_XXS',
    repo: 'ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF',
    file: 'Swift-Qwen3.8-Flash-Next-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf',
    quant: 'IQ3_XXS',
    size: 75966073120,
    quality: 'strong',
    purposes: ['general', 'coding'],
    summary: 'Swift 1.5 (Qwen3.8 Flash Next, IQ3_XXS) runs without the draft layers (MTP).',
    summaryDe: 'Swift 1.5 (Qwen3.8 Flash Next, IQ3_XXS) läuft ohne die Entwurfsschichten (MTP).',
    needsCard: 17510,
    needsRam: 34714,
    backend: 'strata',
    licence: 'other',
    reader: 907_543_520,
  },
  'strata-swift-1-5-iq2-xs': {
    label: 'Swift 1.5 IQ2_XS',
    repo: 'ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF',
    file: 'Swift-Qwen3.8-Flash-Next-GSQ-RCO-IQ2_XS-00001-of-00002.gguf',
    quant: 'IQ2_XS',
    size: 68152167168,
    quality: 'good',
    purposes: ['general', 'coding'],
    summary: 'Swift 1.5’s 2-bit file for PCs with less memory, without MTP.',
    summaryDe: 'Swift 1.5 als 2-Bit-Datei für PCs mit weniger Speicher, ohne MTP.',
    needsCard: 16896,
    needsRam: 27136,
    backend: 'strata',
    licence: 'other',
    reader: 907_543_520,
  },
  // The shipped candidate of Edge0 (`pairs/candidates.toml`): the released model folder, whose picture reader
  // `mmproj-BF16.gguf` is pinned beside it (`[candidate.projector]`). The floor is the folder setup's own.
  'edge0-145b-q3k': {
    label: 'Edge0 145B Q3_K',
    repo: 'Edge0/Edge0-145B-q3k',
    file: 'Edge0-145B-q3k',
    quant: 'Q3_K',
    size: 105_367_159_157,
    quality: 'very_strong',
    purposes: ['general', 'coding'],
    summary: 'Edge0’s own 145B mixture-of-experts model in its released folder: the strongest answers here; needs an NVIDIA card and about 64 GB of system memory.',
    summaryDe: 'Das eigene 145B-Mixture-of-Experts-Modell von Edge0 in seinem veröffentlichten Ordner: die stärksten Antworten hier; braucht eine NVIDIA-Karte und rund 64 GB Systemspeicher.',
    needsCard: 16384,
    needsRam: 51200,
    backend: 'edge0',
    licence: 'other',
    reader: 907_543_008,
  },
  'strata-unsloth-ud-iq4-xs': {
    label: 'Qwen3.8 Flash Next UD-IQ4_XS (Unsloth)',
    repo: 'unsloth/Qwen3.8-Flash-Next-GGUF',
    file: 'UD-IQ4_XS/Qwen3.8-Flash-Next-UD-IQ4_XS-00001-of-00004.gguf',
    quant: 'UD-IQ4_XS',
    size: 93672359738,
    quality: 'very_strong',
    purposes: ['general', 'coding'],
    summary: 'Qwen3.8 Flash Next (Unsloth UD-IQ4_XS) without MTP.',
    summaryDe: 'Qwen3.8 Flash Next (Unsloth UD-IQ4_XS) ohne MTP.',
    needsCard: 7644,
    needsRam: 73984,
    backend: 'strata',
    licence: 'other',
    reader: 907_543_008,
  },
};

// --- the rows of a list -----------------------------------------------------------------------------------

type Role = 'recommended' | 'balanced' | 'better_answers' | 'faster' | 'longer_memory' | 'smaller_download' | 'also_good' | 'older_model' | 'manual_setup';
type Kind = 'card' | 'experts_in_memory' | 'processor';
type Class = 'fast' | 'smooth' | 'slow';

/** One measured figure of the shipped measurements (`pairs/measured/`): the rig, the build and the day. */
interface Measured {
  readonly kind: 'measured';
  readonly tokens_per_second: number;
  readonly build: string;
  readonly flavour?: string;
  readonly build_differs: boolean;
  readonly measured_on: string;
  readonly vram_mib: number;
  readonly gpu_count: number;
  readonly ram_mib: number;
}

/** The PC of the native run: an RTX 5090 (32607 MiB, driver 621.14) with 95862 MiB of system memory. */
const RIG = { vram_mib: 32607, gpu_count: 1, ram_mib: 95862 } as const;

/** Swift 1.5 IQ3_S on Strata 0.1.57 (cuda13) on that PC, 2026-11-11: the mean of five short chats. */
const SWIFT_MEASURED: Measured = { kind: 'measured', tokens_per_second: 118.7, build: '0.1.57', flavour: 'cuda13', build_differs: false, measured_on: '2026-11-11', ...RIG };

/** gpt-oss 20B on llama.cpp b11960 (cuda 13.4) on a PC of that card, 2026-11-03. */
const GPT_OSS_MEASURED: Measured = { kind: 'measured', tokens_per_second: 426.5, build: 'b11960', flavour: 'cuda-13.4', build_differs: false, measured_on: '2026-11-03', vram_mib: 32607, gpu_count: 1, ram_mib: 93184 };

/** The caution of a pack pair when the page file has a fixed size and the free Windows commit is short (`commit_tight`); a page file Windows manages never carries it. The figures of the native run. */
const COMMIT_TIGHT = [{ kind: 'commit_tight', needs_mib: 78592, free_mib: 75776 }] as const;

interface Row {
  readonly id: string;
  readonly role: Role;
  readonly kind: Kind;
  /** The memory (context) the pair runs with; below 32K the judge lowered it. */
  readonly context: number;
  /** What stands on the card and in system memory, in MiB. */
  readonly card: number | null;
  readonly ram: number | null;
  readonly speed: Class | Measured;
  /** What the judge warns of for this pair on this machine. */
  readonly cautions?: readonly object[];
}

const row = (id: string, role: Role, kind: Kind, context: number, card: number | null, ram: number | null, speed: Class | Measured): Row => ({
  id,
  role,
  kind,
  context,
  card,
  ram,
  speed,
});

/** The lead word of a top pair (`PairLead`). */
type Lead = 'best_balance' | 'best_but_slow' | 'only_fit';

/** The pair as the Rust types write it: `Pair` of `src/product/pairs/types.rs`. */
function wirePair(entry: Row, top: boolean, lead: Lead) {
  const fact = CANDIDATES[entry.id];
  if (fact === undefined) throw new Error(`the fixture has no candidate ${entry.id}`);
  // A pair whose model reads images has its picture reader on, as the setup turns it on wherever it
  // fits: its bytes are in the download, and in the figure of the card (or of the system memory) where
  // the reader stands there for as long as the model runs. Strata's starts with the first picture and
  // holds nothing between pictures, so its figures are the model's alone; Edge0's runs on the processor
  // and takes nothing of the card either.
  const reader = fact.reader ?? 0;
  const readerMib = fact.backend === 'strata' || fact.backend === 'edge0' ? 0 : Math.floor(reader / MIB);
  return {
    id: entry.id,
    label: fact.label,
    summary: fact.summary,
    summary_de: fact.summaryDe,
    role: entry.role,
    backend: fact.backend ?? 'llama-cpp',
    engine_installed: null,
    engine_route: { kind: 'automatic' },
    repo: fact.repo,
    file: fact.file,
    quant: fact.quant,
    licence: fact.licence ?? 'apache-2.0',
    size_bytes: fact.size,
    already_here: null,
    upgrade: null,
    prepare_bytes: 0,
    found_bytes: 0,
    quality: fact.quality,
    purposes: fact.purposes,
    placement: {
      kind: entry.kind,
      context: entry.context,
      ...(entry.context < CONTEXT ? { lowered_from: CONTEXT } : {}),
      card_mib: entry.card === null || entry.kind === 'processor' ? entry.card : entry.card + readerMib,
      ram_mib: entry.ram === null || entry.kind !== 'processor' ? entry.ram : entry.ram + readerMib,
      ...(entry.kind === 'processor' ? { gpu_layers: 0 } : {}),
    },
    speed: typeof entry.speed === 'string' ? { kind: 'estimated', class: entry.speed } : entry.speed,
    download_bytes: fact.size + reader,
    download_seconds: secondsOf(fact.size + reader),
    reference_mbit: REFERENCE_MBIT,
    setup: { kind: 'one_button' },
    ...(top ? { lead } : {}),
    ...(entry.cautions === undefined ? {} : { cautions: entry.cautions }),
    needs_card_mib: fact.needsCard,
    needs_ram_mib: fact.needsRam,
    basis: typeof entry.speed === 'string' ? 'estimated' : 'measured',
    ...(fact.reader === undefined ? {} : { vision: { bytes: fact.reader, on: true, here: false } }),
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
    upgrade: null,
    prepare_bytes: 0,
    found_bytes: 0,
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
  /** The lists by engine: the rows of each engine, the best of them first. */
  readonly groups?: readonly (readonly Row[])[];
  /** The pairs that fit nowhere, listed one each (`too_big`); `tooBig` is their count then. */
  readonly tooBigRows?: readonly Row[];
}

/** The lists by engine: each group is the rows of one engine, the best of them (the top of its group) first. */
function wireByEngine(groups: readonly (readonly Row[])[], lead: Lead) {
  return groups.flatMap(([top, ...alternatives]) =>
    top === undefined
      ? []
      : [
          {
            backend: CANDIDATES[top.id]?.backend ?? 'llama-cpp',
            top: wirePair({ ...top, role: 'recommended' }, true, lead),
            alternatives: alternatives.map((entry) => wirePair(entry, false, lead)),
          },
        ],
  );
}

function wireList(listing: Listing) {
  const [top, ...alternatives] = listing.rows;
  const lead = listing.lead ?? 'best_balance';
  return {
    purpose: listing.purpose,
    top: top === undefined ? null : wirePair(top, true, lead),
    alternatives: alternatives.map((entry) => wirePair(entry, false, lead)),
    manual: listing.manual === true ? [manualPair()] : [],
    ...(listing.groups === undefined ? {} : { by_engine: wireByEngine(listing.groups, lead) }),
    left_out: { too_big: listing.tooBig, too_slow: listing.tooSlow ?? 0, disk_short: listing.diskShort ?? 0, engine_unavailable: 0 },
    ...(listing.nothing === undefined ? {} : { nothing: listing.nothing }),
    ...(listing.tooBigRows === undefined ? {} : { too_big: listing.tooBigRows.map((entry) => wirePair(entry, false, lead)) }),
  };
}

// --- the machines ----------------------------------------------------------------------------------------

const CARD = { judged_on: { kind: 'card' } } as const;
const NO_CARD = { judged_on: { kind: 'processor', because: 'no_card' } } as const;

const SWIFT = 'strata-swift-1-5-iq3-s';
const QWEN36 = 'qwen3.6-35b-a3b-iq4-xs';
const EDGE0 = 'edge0-145b-q3k';
/** The memory edge0-infer's own default gives the folder (`FOLDER_CONTEXT` of the Hugging Face fixture). */
const EDGE0_CONTEXT = 131_072;

/** How the free Windows commit and the engine build the speed was measured on stand: the default is the native run's. */
type Commit = 'ample' | 'tight' | 'other_build';

/**
 * The demo PC: one RTX 5090 (32607 MiB) with 95862 MiB of system memory and a terabyte of disk, as the
 * native run found it. The library puts Swift 1.5 IQ3_S on Strata first there (measured, curated
 * for the class: `curation_tests::on_the_class_of_the_maintainer_swift_is_the_overall_top`), with the
 * alternatives of `rank_tests::a_24_gib_card_shows_three_alternatives_by_their_roles`; the figures of the
 * llama.cpp pairs are those of `wire/pairs.json` (case card24), the 120B model's those of the native run.
 */
function card32(commit: Commit, manual: boolean) {
  const swift: Row = {
    ...row(SWIFT, 'recommended', 'experts_in_memory', CONTEXT, 30570, 50373, commit === 'other_build' ? { ...SWIFT_MEASURED, build: '0.1.55', build_differs: true } : SWIFT_MEASURED),
    ...(commit === 'tight' ? { cautions: COMMIT_TIGHT } : {}),
  };
  const qwen36 = (role: Role) => row(QWEN36, role, 'card', CONTEXT, 19659, null, 'fast');
  const gptOss20 = (role: Role) => row('gpt-oss-20b', role, 'card', CONTEXT, 15132, null, GPT_OSS_MEASURED);
  const mistral = row('mistral-small-3.2-24b', 'also_good', 'card', CONTEXT, 20837, null, 'fast');
  const qwen35 = row('qwen3.5-9b', 'also_good', 'card', CONTEXT, 8539, null, 'fast');
  const gptOss120 = row('gpt-oss-120b', 'also_good', 'experts_in_memory', CONTEXT, 6546, 58256, 'fast');
  const list = (purpose: Purpose, third: Row) =>
    wireList({
      purpose,
      rows: [swift, qwen36('faster'), gptOss20('smaller_download'), third],
      groups: [[swift], [qwen36('recommended'), gptOss20('smaller_download'), third, gptOss120]],
      tooBig: 0,
      manual,
    });
  return {
    basis: 'measured',
    machine: { ...CARD, card_mib: 32607, cards: 1, ram_mib: 95862, free_disk_bytes: 1_254_935_756_800 },
    lists: [list('general', mistral), list('coding', qwen35)],
  };
}

/**
 * The demo PC with the released Edge0 folder leading: its experts stay in system memory, so the card holds
 * about 20 GB; the picture reader runs on the processor (about 1 GB of system memory while the model runs,
 * not counted), so images are on here as everywhere. llama.cpp keeps a group of its own.
 */
function edge0Machine() {
  const edge0 = row(EDGE0, 'recommended', 'experts_in_memory', EDGE0_CONTEXT, 20480, 53248, 'fast');
  const qwen36 = (role: Role) => row(QWEN36, role, 'card', CONTEXT, 19659, null, 'fast');
  const gptOss20 = (role: Role) => row('gpt-oss-20b', role, 'card', CONTEXT, 15132, null, GPT_OSS_MEASURED);
  const list = (purpose: Purpose) =>
    wireList({
      purpose,
      rows: [edge0, qwen36('faster'), gptOss20('smaller_download')],
      groups: [[edge0], [qwen36('recommended'), gptOss20('smaller_download')]],
      tooBig: 0,
    });
  return {
    basis: 'estimated',
    machine: { ...CARD, card_mib: 32607, cards: 1, ram_mib: 95862, free_disk_bytes: 1_254_935_756_800 },
    lists: [list('general'), list('coding')],
  };
}

/**
 * A colleague's PC: an RTX 4090 (24564 MiB) with 47.6 GiB (48742 MiB) of system memory, Strata
 * installed. The lists of `tier24_tests` with the shipped candidates: Strata leads with Swift 1.5
 * IQ3_XXS in its low-RAM mode; gpt-oss 120B and Unsloth's UD-IQ4_XS fit nowhere and are listed under
 * `too_big` at their least context, with what they need.
 */
function rtx4090() {
  const xxs = row('strata-swift-1-5-iq3-xxs', 'recommended', 'experts_in_memory', CONTEXT, 23029, 29326, 'fast');
  const iq2 = row('strata-swift-1-5-iq2-xs', 'faster', 'experts_in_memory', CONTEXT, 23029, 21875, 'fast');
  const iq3s = row(SWIFT, 'better_answers', 'experts_in_memory', CONTEXT, 23029, 36744, 'fast');
  // Measured on a 32 GB card: a comparison here, never "measured" on this PC (`same_rig`).
  const gptOss20 = (role: Role) => row('gpt-oss-20b', role, 'card', CONTEXT, 15132, null, 'fast');
  const qwen36 = row(QWEN36, 'also_good', 'card', CONTEXT, 19659, null, 'fast');
  const tooBigRows = [row('gpt-oss-120b', 'also_good', 'experts_in_memory', 8192, null, null, 'fast'), row('strata-unsloth-ud-iq4-xs', 'also_good', 'experts_in_memory', 8192, null, null, 'fast')];
  const list = (purpose: Purpose) =>
    wireList({
      purpose,
      rows: [xxs, iq2, iq3s, gptOss20('also_good')],
      groups: [[xxs, iq2, iq3s], [gptOss20('recommended'), qwen36]],
      tooBig: tooBigRows.length,
      tooBigRows,
    });
  return {
    basis: 'estimated',
    machine: { ...CARD, card_mib: 24564, cards: 1, ram_mib: 48742, free_disk_bytes: 1_254_935_756_800 },
    lists: [list('general'), list('coding')],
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

/** No graphics card read, 16 GB of system memory: everything runs on the processor; the 4B model
 *  answers smoothly, the 9B one slowly. */
function nocard() {
  return {
    basis: 'estimated',
    machine: { ...NO_CARD, card_mib: null, cards: 0, ram_mib: 16 * 1024, free_disk_bytes: 200 * GIB },
    lists: [
      wireList({
        purpose: 'general',
        rows: [
          row('qwen3.5-4b', 'recommended', 'processor', CONTEXT, null, 4711, 'smooth'),
          row('qwen3.5-2b', 'faster', 'processor', CONTEXT, null, 2648, 'fast'),
          row('qwen3.5-9b', 'also_good', 'processor', CONTEXT, null, 7515, 'slow'),
        ],
        tooBig: 7,
      }),
      wireList({
        purpose: 'coding',
        rows: [
          row('qwen3.5-4b', 'recommended', 'processor', CONTEXT, null, 4711, 'smooth'),
          row('qwen3.5-9b', 'also_good', 'processor', CONTEXT, null, 7515, 'slow'),
        ],
        tooBig: 6,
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
      wireList({ purpose: 'coding', rows: [], tooBig: 7, nothing: small('Qwen3.5 4B', 3943) }),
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
      return card32('other_build', false);
    case 'strata':
      return card32('tight', true);
    case 'edge0':
      return edge0Machine();
    case 'rtx4090':
      return rtx4090();
    case 'off':
      return NO_PAIRS;
    case 'card32':
      return card32('ample', false);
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

/** `lists` with the top pair of the first one offering the draft layers to the row `?upgrade=` names. */
function withUpgrade(lists: readonly PurposeList[], search: string): readonly PurposeList[] {
  const key = new URLSearchParams(search).get('upgrade');
  const top = lists[0]?.top;
  if (key === null || top === undefined || top === null) return lists;
  const upgraded = { ...top, already_here: key, upgrade: { key, download_bytes: Math.round(4.9 * GIB), draft_layers: true } };
  return lists.map((list, index) => (index === 0 ? { ...list, top: upgraded } : list));
}

const VISION_PAIRS = ['on', 'here', 'memory', 'room', 'disk'] as const;
type VisionPair = (typeof VISION_PAIRS)[number];
/** The states a pair can be put in, by engine: a reader that takes nothing of the card has no memory or room cost, and Strata's not even the disk. */
const VISION_PAIRS_OF: Readonly<Record<string, readonly VisionPair[]>> = { strata: ['on', 'here'], edge0: ['on', 'here', 'disk'] };
const VISION_COSTS = {
  memory: { kind: 'lowers_memory', from: CONTEXT, to: CONTEXT / 2 },
  room: { kind: 'no_room' },
  disk: { kind: 'disk_short' },
} as const;

/**
 * `pair` with its picture reader as `?pairvision=` says: on (the default: its bytes are in the
 * download), already here (nothing to download for it), or off for a cost (its bytes are in neither
 * the download nor the card's figure). A pair that reads no images stays as it is, and so does a Strata
 * pair but for "already here": its reader holds no card memory between pictures, so the setup turns it
 * on on every PC and there is no cost to name. An Edge0 pair's reader runs on the processor, so it has
 * no memory or room cost either: only the disk can leave it off.
 */
function withReader(pair: Pair, kind: VisionPair): Pair {
  const bytes = pair.vision?.bytes;
  if (kind === 'on' || bytes === undefined || !(VISION_PAIRS_OF[pair.backend] ?? VISION_PAIRS).includes(kind)) return pair;
  const off = kind !== 'here';
  const mib = Math.floor(bytes / MIB);
  const { card_mib: card, ram_mib: ram } = pair.placement ?? { card_mib: null, ram_mib: null };
  // Edge0's reader is in no figure of the placement, so switching it off moves none.
  const placement = pair.placement === null || !off || pair.backend === 'edge0' ? pair.placement : { ...pair.placement, card_mib: pair.placement.kind === 'processor' || card === null ? card : card - mib, ram_mib: pair.placement.kind === 'processor' && ram !== null ? ram - mib : ram };
  return {
    ...pair,
    placement,
    vision: { bytes, on: !off, here: kind === 'here', cost: off ? VISION_COSTS[kind] : null },
    download_bytes: pair.download_bytes - bytes,
    download_seconds: secondsOf(pair.download_bytes - bytes),
  };
}

/** `lists` with the picture reader of every judged pair as `?pairvision=` asks for it; the default is on. */
function withVision(lists: readonly PurposeList[], search: string): readonly PurposeList[] {
  const asked = new URLSearchParams(search).get('pairvision');
  const kind = VISION_PAIRS.find((name) => name === asked);
  if (kind === undefined) return lists;
  const read = (pair: Pair): Pair => withReader(pair, kind);
  return lists.map((list) => ({
    ...list,
    top: list.top === null ? null : read(list.top),
    alternatives: list.alternatives.map(read),
    by_engine: list.by_engine?.map((entry) => ({ ...entry, top: read(entry.top), alternatives: entry.alternatives.map(read) })),
  }));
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
      lists: withVision(withUpgrade(recommendation.lists, search), search).map((list) => ({
        ...list,
        top: list.top === null ? null : withEngine(list.top),
        alternatives: list.alternatives.map(withEngine),
        by_engine: list.by_engine?.map((entry) => ({ ...entry, top: withEngine(entry.top), alternatives: entry.alternatives.map(withEngine) })),
        manual: list.manual.map(withEngine),
        too_big: list.too_big?.map(withEngine),
      })),
    },
  };
}
