// What the start page works out from the dashboard before it draws anything: the GPU's memory split
// into the model, the apps that borrowed the card and everything else; the same for system memory
// and for the part of a model's file that stays on the disk, on one scale the three bars share; the
// context in use; and the speed figures of a time range. Pure, so that a test can run them over the
// scenario files. Nothing here is estimated: a number the daemon does not report stays `null` and
// the page says so, and a difference that would go under zero is `null` too.
import type { Dashboard, ModelRow, TelemetryHistory } from '../../api';
import { borrowerHoldsGpu, type LiveState } from '../../app/liveState';
import { type Format, type I18n } from '../../i18n';
import { rowEngineName } from '../engines/words';
import { MIN_SPEED_TOKENS } from '../speed/speedMath';
import { M_SUFFIX, TOKENS_PER_M, tokenSize } from '../../lib/tokens';

const MIB_PER_GB = 1024;

/** The model a state is about, found in the catalog rows by its key. */
export function rowOf(dashboard: Dashboard, key: string | null): ModelRow | undefined {
  return key === null ? undefined : dashboard.models.models.find((row) => row.key === key);
}

/** The engine's name for the head's facts, as every screen names it (`rowEngineName`). */
export function engineOf(row: ModelRow | undefined, i18n: I18n): string | null {
  if (row === undefined) return null;
  const label = rowEngineName(i18n, row);
  return label === '' ? null : label;
}

// --- the public address ------------------------------------------------------------------------

/** What an app types, from the one source every screen uses (`lib/address`). */
export { addressOf } from '../../lib/address';

/**
 * The names a client can send in the `model` field, taken out of the catalog row's alias list
 * (`swift-fast,swift-iq3-262k`, one list, commas between). The **first** served name is the one to
 * show and to copy — the one a client should send; the rest stay in the row's tooltip. A row that
 * names no alias is asked for by its key.
 */
export function servedNamesOf(alias: string, key: string): { readonly served: string; readonly extra: readonly string[] } {
  const names = alias
    .split(',')
    .map((name) => name.trim())
    .filter((name) => name !== '');
  const served = names[0] ?? key;
  return { served, extra: names.slice(1) };
}

/**
 * The saved memory the card names, "Saved memory of {model}: {size}", or `null` when there is none to
 * name. The model is the one the daemon put aside (`live.model`) while it sleeps or the card is lent
 * with its own model on it. While a borrower holds the card and none of the daemon's models is
 * loaded, `live.model` can be only the model last requested, so the saved memory is named only when
 * the daemon itself remembers that model (`hibernation.remembered_model`).
 */
export function savedOf(live: LiveState, status: Dashboard['status'], cacheBytes: number): { readonly model: string; readonly bytes: number } | null {
  if ((live.kind !== 'lent' && live.kind !== 'sleeping') || live.model === null || cacheBytes <= 0) return null;
  // A sleep that kept nothing names no saved memory: the bytes are other models'.
  if (live.kind === 'sleeping' && !status.hibernation.conversation_kept) return null;
  if (borrowerHoldsGpu(live) && status.hibernation.remembered_model !== live.model.key) return null;
  return { model: live.model.name, bytes: cacheBytes };
}

// --- the GPU's memory ---------------------------------------------------------------------------

export interface Loan {
  readonly holder: string;
  readonly mib: number;
}

type Process = NonNullable<Dashboard['gpu']>['processes'][number];

/**
 * What each borrower of the card holds, one loan per holder name. A borrower's memory is held by
 * its children as a rule (an engine started through a launcher, a speech process), not by the
 * process the lease names, so the loan is the sum of every process the daemon marks with the holder
 * (`lease_holder`: the holder's process and its descendants, found by the parent chain). A daemon
 * that marks nothing leaves the older reading: the holder's own process, found by its PID. Never by
 * a likeness of names: a process called like the holder is not its loan, and a process of another
 * borrower or of no borrower is not counted twice.
 */
function loansOf(holders: Dashboard['status']['lease']['holders'], processes: readonly Process[]): Loan[] {
  const pidsOf = new Map<string, Set<number>>();
  for (const holder of holders) pidsOf.set(holder.holder, (pidsOf.get(holder.holder) ?? new Set()).add(holder.pid));
  return [...pidsOf].flatMap(([holder, pids]): Loan[] => {
    const marked = processes.filter((process) => process.lease_holder === holder);
    const own = marked.length > 0 ? marked : processes.filter((process) => pids.has(process.pid) && (process.lease_holder ?? null) === null);
    return own.length === 0 ? [] : [{ holder, mib: own.reduce((sum, process) => sum + process.used_mib, 0) }];
  });
}

export interface GpuMemory {
  /** The card's name as the driver reports it. */
  readonly name: string;
  readonly totalMib: number;
  readonly usedMib: number;
  /**
   * The model's share of the card; zero while no model is loaded. Its processes' own figure where
   * the board lists one, else the share the daemon attributed (`model_share_mib`: the rise of this
   * launch's load under WDDM, or its estimate), so a loaded model always has its part.
   */
  readonly modelMib: number;
  /** A running model the daemon attributed no share to at all (a daemon older than the share). */
  readonly modelUnknown: boolean;
  /** What each borrower holds: its process and everything it started (`loansOf`). */
  readonly loans: readonly Loan[];
  /** The rest: other apps and the desktop itself. */
  readonly othersMib: number;
}

/** The card's memory, or `null` when the daemon could not read it (the page then says so). */
export function gpuMemoryOf(dashboard: Pick<Dashboard, 'gpu' | 'status'>): GpuMemory | null {
  const gpu = dashboard.gpu;
  const total = gpu?.memory_total_mib ?? null;
  const used = gpu?.memory_used_mib ?? null;
  if (gpu === null || !gpu.available || total === null || total <= 0 || used === null) return null;
  const share = gpu.model_memory_mib ?? gpu.model_share_mib;
  const model = Math.min(used, Math.max(0, share ?? 0));
  const loans = loansOf(dashboard.status.lease.holders, gpu.processes);
  const lent = loans.reduce((sum, loan) => sum + loan.mib, 0);
  return {
    name: gpu.name,
    totalMib: total,
    usedMib: used,
    modelMib: model,
    modelUnknown: gpu.model_pid !== null && share === null,
    loans,
    othersMib: Math.max(0, used - model - lent),
  };
}

/**
 * What the model holds in system memory: its processes' resident figure where the host reads one,
 * else the share the daemon attributed (`model_ram_share_mib`, the rise of this launch's load on
 * Windows); `null` with no model or no figure.
 */
export function modelRamMibOf(dashboard: Pick<Dashboard, 'gpu'>): number | null {
  const gpu = dashboard.gpu;
  if (gpu?.model_pid == null) return null;
  return gpu.model_rss_mib ?? gpu.model_ram_share_mib;
}

/** MiB as GB (1024 to the unit, as the card is sold). */
export function toGb(mib: number): number {
  return mib / MIB_PER_GB;
}

// --- the three places a model's weights stand (F7) ---------------------------------------------

const BYTES_PER_MIB = 1024 * 1024;

/** The system memory bar: the model's own part, the rest of the machine's, and the installed size. */
export interface RamPool {
  /** What the model's processes hold in RAM, as the host read it. */
  readonly modelMib: number;
  /** What the other apps hold; `null` when the host publishes no figure of the memory in use. */
  readonly othersMib: number | null;
  /** The installed size; `null` when the inventory names none. */
  readonly installedMib: number | null;
}

/** The three bars of the memory card, each on its own scale: the card, system memory, the disk. */
export interface MemoryPools {
  /** The system memory bar; `null` when the host reports no resident figure for the model. */
  readonly ram: RamPool | null;
  /**
   * The machine's memory in use (`memory_used_mib`, FT1), as the host reports it; `null` when it
   * names none. The bar of `ram` splits it into the model's part and the other apps' part, and the
   * line the card shows for a machine with no model standing in memory states used and installed.
   */
  readonly usedMib: number | null;
  /** The model's file, in MiB; `null` when the daemon has not weighed it. */
  readonly fileMib: number | null;
  /** What of the model's **own files** the backend has mapped, in MiB (`model_mapped_mib`);
   *  `null` where the host read no mappings. */
  readonly mappedMib: number | null;
  /** Whether the disk row is the measured mapping (`true`) or the arithmetic of the file's size
   *  (`false`). Measured is `true` as soon as the daemon answered `model_disk_only_mib` at all: a
   *  measured zero is an answer — nothing of the model is left on the disk — and does not fall back. */
  readonly measured: boolean;
  /** What stands on the disk and is read when the engine touches it: the kernel's measured figure
   *  where the daemon has one, else the file less the card less system memory. `null` when nothing
   *  streams, and when a figure of the arithmetic is missing — never a negative. */
  readonly streamedMib: number | null;
}

/** `mib` when it is a whole positive amount, `null` when the arithmetic would go to or under zero. */
function positiveDifference(mib: number): number | null {
  return mib > 0 ? mib : null;
}

/**
 * The card's three bars from the dashboard: the GPU as `gpuMemoryOf` split it, the model's
 * resident system memory beside it, and the part of the model that stays on the disk. Where the
 * daemon read the backend's mappings the third is that measurement — mapped model
 * files less what of them is in RAM now — and the file's size enters nowhere; where it answered
 * `null`, the older arithmetic of the three figures stands. A bar whose figure the daemon does not
 * report is absent (`null`), and so is a disk part that would be negative: nothing is estimated and
 * nothing is clamped to zero to fill a bar.
 */
export function memoryPoolsOf(dashboard: Dashboard, gpu: GpuMemory | null, installedMib: number | null): MemoryPools {
  const resident = positive(modelRamMibOf(dashboard));
  const usedMib = positive(dashboard.host?.memory_used_mib);
  // The other apps' part is what the host has in use less the model's own; the sidebar meter draws
  // the same split, so the two never disagree on the machine's memory.
  const others = usedMib === null || resident === null ? null : Math.max(0, usedMib - resident);
  const ram: RamPool | null = resident === null ? null : { modelMib: resident, othersMib: others, installedMib };
  const running = rowOf(dashboard, dashboard.status.model);
  const bytes = running?.artifact_bytes ?? null;
  const fileMib = bytes !== null && bytes > 0 ? Math.floor(bytes / BYTES_PER_MIB) : null;
  if (running !== undefined && NO_DISK_ROW.has(running.engine_family)) {
    return { ram, usedMib, fileMib, mappedMib: null, measured: false, streamedMib: null };
  }
  const diskOnly = dashboard.gpu?.model_disk_only_mib ?? null;
  const measured = diskOnly !== null;
  const mappedMib = positive(dashboard.gpu?.model_mapped_mib);
  const arithmetic =
    fileMib === null || ram === null || gpu === null ? null : positiveDifference(fileMib - gpu.modelMib - ram.modelMib);
  const streamedMib = measured ? positiveDifference(diskOnly) : arithmetic;
  return { ram, usedMib, fileMib, mappedMib, measured, streamedMib };
}

/**
 * Engines for which neither source of the disk row is true, so the card draws none. Edge0's folder
 * holds files a launch never reads (the other D/U precision), its card holds a copy of experts its
 * RAM arena already holds, and its PLE table (`ple-fp8.gguf`, ~48 GiB) is read from the disk with
 * direct I/O (`ple-io=direct`), which neither the file arithmetic nor a kernel mapping sees: the
 * arithmetic said 24 GB where ~48 GiB is read from the disk (native run, 2026-11-14).
 */
const NO_DISK_ROW: ReadonlySet<string> = new Set(['edge0']);

// --- the context --------------------------------------------------------------------------------

export interface ContextUse {
  /** The highest number of tokens the context held since the model was loaded; `null` when not reported. */
  readonly peakTokens: number | null;
  /** The window the model was started with; `null` when no model runs. */
  readonly totalTokens: number | null;
}

function positive(value: number | null | undefined): number | null {
  return value !== null && value !== undefined && value > 0 ? value : null;
}

/** The context window and the highest use of it. */
export function contextOf(dashboard: Dashboard, row: ModelRow | undefined): ContextUse {
  const launched = Number(dashboard.runtime?.primary.launch_params.context);
  const total = positive(Number.isFinite(launched) ? launched : null) ?? positive(dashboard.runtime?.slots[0]?.n_ctx) ?? positive(row?.context);
  return { peakTokens: positive(dashboard.telemetry?.totals.context_peak_tokens), totalTokens: total };
}

/** `18432` as `18K`, `262144` as `256K`, `1048576` as `1M`: contexts count in 1024s. */
export function tokensShort(tokens: number, format: Format, unit: string, million: string = M_SUFFIX): string {
  if (tokens < 1000) return format.number(tokens);
  if (tokens >= TOKENS_PER_M) return tokenSize(format, tokens, { thousand: unit, million });
  const thousands = tokens / 1024;
  return `${format.number(thousands, thousands < 100 ? 1 : 0).replace(/[.,]0$/, '')}${unit}`;
}

// --- speed --------------------------------------------------------------------------------------

export const RANGE_5_MIN_MS = 5 * 60_000;
export const RANGE_1_H_MS = 60 * 60_000;
/** A reading older than this is shown as "last measured", not as live. */
export const STALE_MS = 30_000;

export type RangeId = 'm5' | 'h1';

export const RANGES: Readonly<Record<RangeId, number>> = { m5: RANGE_5_MIN_MS, h1: RANGE_1_H_MS };

/** The ranges the data can fill: the hour only when more than ten minutes of it exist. */
export function availableRanges(history: TelemetryHistory | null): readonly RangeId[] {
  const first = history?.samples[0]?.t_ms;
  const last = history?.samples.at(-1)?.t_ms;
  if (first === undefined || last === undefined || history === null || history.samples.length < 2) return ['m5'];
  return last - first > 2 * RANGE_5_MIN_MS ? ['m5', 'h1'] : ['m5'];
}

export interface SpeedView {
  /** Decode speed per sample, oldest first; `null` where nothing was decoded. */
  readonly values: readonly (number | null)[];
  /** The time of each sample (epoch ms), as the daemon stamped it. */
  readonly times: readonly number[];
  /** The newest reading anywhere in the history (not only in the range). */
  readonly latest: { readonly value: number; readonly atMs: number } | null;
  readonly average: number | null;
  readonly peak: number | null;
  readonly promptAverage: number | null;
  /** The end of the data (the newest sample's time), the "now" of the range. */
  readonly endMs: number | null;
}

const decoded = (value: number | null): number | null => (value !== null && value > 0 ? value : null);

function mean(values: readonly number[]): number | null {
  return values.length === 0 ? null : values.reduce((sum, value) => sum + value, 0) / values.length;
}

/**
 * The newest answer as the samples saw it, stamped with the newest decoding sample. While the model
 * still decodes that is the newest sample. Once an idle sample has followed, the answer is over and
 * its last sample holds mostly idle time: a 5-second sample is a throughput, and FreeToken's closing
 * one read 0.3 t/s after a 12.6 t/s stretch. The answer is then the highest sample of its
 * unbroken run, the one nearest to the speed the engine answered at.
 */
function latestOf(all: readonly Sample[]): { readonly value: number; readonly atMs: number } | null {
  let end = all.length - 1;
  while (end >= 0 && decoded(all[end]?.decode_tps ?? null) === null) end -= 1;
  const last = all[end];
  if (last === undefined) return null;
  let start = end;
  let value = 0;
  while (start >= 0) {
    const speed = decoded(all[start]?.decode_tps ?? null);
    if (speed === null) break;
    value = Math.max(value, speed);
    start -= 1;
  }
  // The answer's tokens, by the rule the requests follow (`MIN_SPEED_TOKENS`): a 4-token answer read
  // "282" on the samples of a llama.cpp model while the same answer of Strata read "–".
  if (tooFew(generatedBetween(all, start + 1, end))) return null;
  const newest = decoded(last.decode_tps) ?? 0;
  return { value: end === all.length - 1 ? newest : value, atMs: last.t_ms };
}

type Sample = TelemetryHistory['samples'][number];

/**
 * The tokens the engine generated from the sample before `from` to the sample `to` (indexes of
 * `all`), read off its running total; `null` where it reports none. With no sample before `from`,
 * the count starts at `from` itself.
 */
function generatedBetween(all: readonly Sample[], from: number, to: number): number | null {
  const end = all[to]?.generated ?? null;
  const start = all[Math.max(0, from - 1)]?.generated ?? null;
  return end === null || start === null ? null : Math.max(0, end - start);
}

/** Whether a known token count is too small for a speed: an unknown one is not judged. */
const tooFew = (tokens: number | null): boolean => tokens !== null && tokens < MIN_SPEED_TOKENS;

/** The speed figures of the last `rangeMs` of `history`. Idle samples are gaps, never zeros. */
export function speedOf(history: TelemetryHistory | null, rangeMs: number): SpeedView {
  const all = history?.samples ?? [];
  const endMs = all.at(-1)?.t_ms ?? null;
  const inRange = endMs === null ? [] : all.filter((sample) => sample.t_ms > endMs - rangeMs);
  // Answers too short for a speed (`MIN_SPEED_TOKENS`) in the whole range give no line, average or
  // peak, as the engines' per-request figures do (`rangeSpeedOf`).
  const short = tooFew(generatedBetween(all, all.length - inRange.length, all.length - 1));
  const decodes = short ? [] : inRange.flatMap((sample) => decoded(sample.decode_tps) ?? []);
  const prompts = inRange.flatMap((sample) => decoded(sample.prompt_tps) ?? []);
  return {
    values: inRange.map((sample) => (short ? null : decoded(sample.decode_tps))),
    times: inRange.map((sample) => sample.t_ms),
    latest: latestOf(all),
    average: mean(decodes),
    peak: decodes.length === 0 ? null : Math.max(...decodes),
    promptAverage: mean(prompts),
    endMs,
  };
}

/** How many of the daemon's recent requests ended inside the range; `capped` when the list may have dropped some. */
export function requestsIn(
  recent: readonly { readonly ended_ms: number }[] | undefined,
  endMs: number,
  rangeMs: number,
  cap: number,
): { readonly count: number; readonly capped: boolean } | null {
  if (recent === undefined || recent.length === 0) return null;
  const count = recent.filter((request) => request.ended_ms > endMs - rangeMs).length;
  return { count, capped: recent.length >= cap && count === recent.length };
}

/** How many recent requests the daemon keeps (`RECENT_REQUESTS_CAP` of the performance module). */
export const RECENT_REQUESTS_CAP = 32;
