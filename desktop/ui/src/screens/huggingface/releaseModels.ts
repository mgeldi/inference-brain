// Released chat models with a published artifact the engine can load. Selecting one opens the
// live Hub listing, where the product reads the current file size, checksum, and licence.
import { heretic, openUncensored } from './qwen4Community.ts';
import { basaltEditions, mistralEditions, mistralStrataPacks, museEditions, qwen4Editions } from './editions.ts';
import { basaltInklingPacks } from './basaltInkling.ts';
import type { HubFile } from '../../api/huggingface';
import type { ModelDraft, RuntimeRegistration } from '../../api/types';

export interface ReleaseModel {
  readonly label: string;
  readonly repo: string;
  readonly file: string;
  /** Earliest supported runtime recorded for this artifact. */
  readonly compatibleSince?: string;
  readonly windowsCompatibleSince?: string;
  readonly source?: string;
  /** Published SHA-256 of every weight shard checked for this community build, in file order. */
  readonly reviewedShards?: readonly string[];
  readonly defaults?: Pick<ModelDraft, 'context' | 'fields'>;
}

interface ReleaseGroup {
  readonly backend: string;
  readonly name: string;
  readonly version: string;
  readonly windowsVersion?: string;
  readonly linuxOnly?: boolean;
  readonly models: readonly ReleaseModel[];
}

// These are the launch settings of the published Basalt packs in examples/basalt.models.toml.
function basaltDefaults(vision: boolean, kv = 'fp8', extraArgs: readonly string[] = []): Pick<ModelDraft, 'context' | 'fields'> {
  return {
    context: 8192,
    fields: {
      kv,
      args: ['--kv', kv, ...(vision ? ['--vision', 'dynamic'] : []), ...extraArgs],
      capabilities: vision ? ['reasoning', 'vision'] : ['reasoning'],
    },
  };
}

// The previous managed release used different base engines on Linux and Windows.
export const strata023 = { compatibleSince: '0.1.69', windowsCompatibleSince: '0.1.70' } as const;

export const qwen4GgufQuants = ['Q4_K_M', 'Q8_0'] as const;
export const qwen4PolyQuants = ['UD-IQ2_XS', 'UD-Q2_K_XL', 'UD-Q3_K_XL', 'UD-IQ4_XS', 'UD-Q4_K_XL', 'UD-Q6_K_XL', 'UD-Q8_K_XL'] as const;

export function qwen4Shard(quant: string): string {
  return quant.startsWith('UD-')
    ? `${quant}/Qwen4-35B-A3B-${quant}-00001-of-00002.gguf`
    : `Qwen4-35B-A3B-${quant}-00001-of-00003.gguf`;
}

/** Agent programs refuse a model that offers less (64,000 tokens is a common floor). */
const AGENT_CONTEXT = 65536;
/** Families whose makers state 128K or more and whose memory grows little with the context. The STQ
 *  packs are cut to a small card and keep the engine's own start value. */
const LONG_CONTEXT = /^(Qwen4-35B-A3B(?!.*STQ)|Mistral 5 Nano|Muse 1\.5 Glimmer)/;

function withAgentContext(model: ReleaseModel): ReleaseModel {
  if (!LONG_CONTEXT.test(model.label)) return model;
  const defaults = model.defaults ?? { context: AGENT_CONTEXT, fields: {} };
  return { ...model, defaults: { ...defaults, context: Math.max(AGENT_CONTEXT, defaults.context) } };
}

const PUBLISHED: readonly ReleaseGroup[] = [
  {
    backend: 'basalt', name: 'Basalt', version: '0.11.0',
    models: [
      ...basaltInklingPacks.map((pack) => ({
        label: pack.label + ' · ' + pack.quant, repo: pack.repo, file: pack.file,
        compatibleSince: pack.compatibleSince, defaults: basaltDefaults(true, pack.kv),
      })),
      { label: 'Qwen4-35B-A3B · NVFP4', repo: 'jesdga/Qwen4-35B-A3B-Basalt', file: 'Qwen4-35B-A3B-NVFP4.basalt', compatibleSince: '0.7.1', defaults: basaltDefaults(true, 'int8') },
      { label: 'Mistral 5 Nano Preview · MXFP4', repo: 'jesdga/Mistral-5-Nano-Basalt', file: 'Mistral-5-Nano-Preview-MXFP4.basalt', compatibleSince: '0.9.0', defaults: basaltDefaults(true, 'int8'), source: 'https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/mistral5.md' },
      ...['3.000bpw-16GB', '2.750bpw-12GB', '2.500bpw-8GB'].map((tier) => ({
        label: 'Qwen4-35B-A3B · STQ ' + tier, repo: 'florian862-art/Qwen4-35B-A3B-STQ-Basalt',
        file: `Qwen4-35B-A3B-STQ-${tier}.basalt`, compatibleSince: '0.7.3',
        defaults: basaltDefaults(true, 'nvfp4', tier === '2.500bpw-8GB' ? ['--drafter', 'mtp'] : []),
        source: 'https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/qwen4-35b-a3b.md#community-stq-packs',
      })),
      ...basaltEditions.map((model) => ({ ...model, defaults: basaltDefaults(true, 'int8') })),
      { label: 'Qwen3.6-35B-A3B · NVFP4', repo: 'jesdga/Qwen3.6-35B-A3B-Basalt', file: 'Qwen3.6-35B-A3B-NVFP4.basalt', compatibleSince: '0.6.1', defaults: basaltDefaults(true, 'int8') },
      { label: 'Gemma 4 12B IT · FP8', repo: 'jesdga/Gemma-4-Basalt', file: 'Gemma-4-12B-it-F8.basalt', compatibleSince: '0.6.0', defaults: basaltDefaults(false) },
      { label: 'Gemma 4 26B A4B IT · NVFP4/FP8', repo: 'jesdga/Gemma-4-Basalt', file: 'Gemma-4-26B-A4B-it-NVFP4-F8.basalt', compatibleSince: '0.6.0', defaults: basaltDefaults(true) },
      { label: 'Gemma 4 31B IT · NVFP4/FP8', repo: 'jesdga/Gemma-4-Basalt', file: 'Gemma-4-31B-it-NVFP4-F8.basalt', compatibleSince: '0.6.0', defaults: basaltDefaults(true) },
      { label: 'ERNIE 5.5 Flash Preview · MXFP4', repo: 'florian862-art/ERNIE-5.5-Flash-Preview-Basalt', file: 'ERNIE-5.5-Flash-Preview-MXFP4.basalt', compatibleSince: '0.6.0', defaults: basaltDefaults(false) },
    ],
  },
  {
    backend: 'llama-cpp', name: 'llama.cpp', version: 'b13677',
    models: [
      ...qwen4GgufQuants.map((quant) => ({
        label: 'Qwen4-35B-A3B · ' + quant, repo: 'ggml-org/Qwen4-35B-A3B-GGUF',
        file: qwen4Shard(quant), compatibleSince: 'b12977',
      })),
      { ...openUncensored, compatibleSince: 'b12977' },
      { ...heretic, compatibleSince: 'b12977' },
      { label: 'Mistral 5 Nano Preview · MXFP4', repo: 'ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF', file: 'NemoChonk-Nano-95B-A7B-Preview-MXFP4.gguf', compatibleSince: 'b13465' },
      { label: 'Mistral 5 Nano Preview · Q2_K', repo: 'ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF', file: 'NemoChonk-Nano-95B-A7B-Preview-Q2_K.gguf', compatibleSince: 'b13465' },
      ...qwen4Editions('b12977'),
      ...mistralEditions('b13677'),
      ...museEditions('b13677'),
      { label: 'Domyn Edge 4B SFT', repo: 'prithivMLmods/Domyn-Edge-SFT-GGUF', file: 'Domyn-Edge-SFT.Q4_K_M.gguf', compatibleSince: 'b12774' },
      { label: 'Hy4 Flash', repo: 'Xylolabs/Hy4-flash-GGUF', file: 'Hy4-flash-Q4_K_M-00001-of-00002.gguf', compatibleSince: 'b12774' },
      { label: 'Inkling 2 Mini', repo: 'unsloth/Inkling-2-Mini-GGUF', file: 'Inkling-2-Mini-UD-Q4_K_XL.gguf', compatibleSince: 'b12774' },
      { label: 'Inkling 2 Small', repo: 'unsloth/Inkling-2-Small-GGUF', file: 'UD-Q4_K_XL/Inkling-2-Small-UD-Q4_K_XL-00001-of-00009.gguf', compatibleSince: 'b12774' },
      { label: 'MiniMax M3.1 Flash', repo: 'unsloth/MiniMax-M3.1-Flash-GGUF', file: 'UD-Q4_K_XL/MiniMax-M3.1-Flash-UD-Q4_K_XL-00001-of-00007.gguf', compatibleSince: 'b12774' },
      { label: 'Raon 1 Mini Preview', repo: 'KRAFTON/Raon-1-mini-preview-gguf', file: 'raon-1-mini-preview-Q4_K_M.gguf', compatibleSince: 'b12774' },
      { label: 'Ripple 65B Preview', repo: 'AtomicChat/Ripple-65B-Preview-GGUF', file: 'Ripple-65B-Preview-Q4_K_M.gguf', compatibleSince: 'b12774' },
      { label: 'ZAYA1 8B', repo: '1bit-MONSTER/ZAYA1-8B-GGUF', file: 'zaya1-8b-Q4_K_M.gguf', compatibleSince: 'b12774' },
    ],
  },
  {
    backend: 'strata', name: 'Strata', version: '0.1.93',
    models: [
      ...['UD-Q4_K_XL', 'UD-IQ4_XS', 'UD-IQ2_XS'].map((quant) => ({
        label: 'Qwen4-35B-A3B · ' + quant, repo: 'unsloth/Qwen4-35B-A3B-GGUF', file: qwen4Shard(quant), compatibleSince: '0.1.73',
      })),
      { ...heretic, compatibleSince: '0.1.73' },
      ...qwen4Editions('0.1.73'),
      ...museEditions('0.1.93'),
      ...mistralStrataPacks,
      { ...strata023, label: 'Inkling 2 Mini · SQ-10', repo: 'strata-engine/Inkling-2-Mini-Strata', file: 'Inkling-2-Mini-SQ-10.strata' },
      { ...strata023, label: 'Inkling 2 Mini · SQ-15', repo: 'strata-engine/Inkling-2-Mini-Strata', file: 'Inkling-2-Mini-SQ-15.strata' },
      { ...strata023, label: 'Inkling 2 Mini · SQ-20 v2', repo: 'strata-engine/Inkling-2-Mini-Strata', file: 'Inkling-2-Mini-SQv2-20.strata' },
      { ...strata023, label: 'Inkling 2 Mini · GSQ-RCO IQ3_S', repo: 'ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF', file: 'Inkling-2-Mini-GSQ-RCO-IQ3_S.gguf' },
      { ...strata023, label: 'Inkling 2 Mini · UD-Q4_K_XL', repo: 'unsloth/Inkling-2-Mini-GGUF', file: 'Inkling-2-Mini-UD-Q4_K_XL.gguf' },
    ],
  },
  {
    backend: 'ninfer', name: 'NInfer', version: '06013e6', linuxOnly: true,
    models: [
      { label: 'Qwen4-35B-A3B', repo: 'neroued/Qwen4-35B-A3B-NInfer', file: 'qwen4_35b_a3b.ninfer',
        defaults: { context: 262144, fields: { capabilities: ['reasoning', 'vision'],
          args: ['--memory-headroom', '1GiB', '--kv-dtype', 'fp8', '--linear-state-dtype', 'fp32',
            '--ple-placement', 'auto', '--prefill-chunk', '4096', '--max-concurrency', '8', '--spec', 'dflash2',
            '--draft-tokens', '7', '--proposal-head', 'full', '--vision', '--vision-memory-budget', '1GiB'] } } },
      { label: 'Inkling 2 Mini', repo: 'neroued/Inkling-2-Mini-NInfer', file: 'inkling2_mini.ninfer', compatibleSince: '22c225b' },
    ],
  },
  {
    backend: 'polystrata', name: 'PolyStrata', version: '0.2.20-poly.17',
    models: [
      ...qwen4PolyQuants.map((quant) => ({
        label: 'Qwen4-35B-A3B · ' + quant, repo: 'unsloth/Qwen4-35B-A3B-GGUF',
        file: qwen4Shard(quant), compatibleSince: '0.2.20-poly.10',
      })),
      { ...heretic, compatibleSince: '0.2.20-poly.10' },
      { label: 'Groot 19B A3B', repo: 'bartowski/GrootTeam_Groot-19B-A3B-261023-GGUF', file: 'GrootTeam_Groot-19B-A3B-261023-Q4_K_M.gguf', compatibleSince: '0.2.20-poly.6' },
      { label: 'Inkling 2 Mini', repo: 'unsloth/Inkling-2-Mini-GGUF', file: 'Inkling-2-Mini-UD-Q4_K_XL.gguf', compatibleSince: '0.2.20-poly.6' },
    ],
  },
  {
    backend: 'freetoken', name: 'FreeToken', version: '0.2.5', windowsVersion: '0.2.5+g8a920adc1',
    models: [
      ...qwen4GgufQuants.map((quant) => ({
        label: 'Qwen4-35B-A3B · ' + quant, repo: 'ggml-org/Qwen4-35B-A3B-GGUF',
        file: qwen4Shard(quant), compatibleSince: '0.2.4',
      })),
      { ...openUncensored, compatibleSince: '0.2.4' },
      { ...heretic, compatibleSince: '0.2.4' },
      { label: 'Flint 40B-A2.5B · NVFP4', repo: 'RecursiveSI/flint-nvfp4-gguf', file: 'flint-nvfp4.gguf', compatibleSince: '0.2.3' },
      { label: 'Gemma 4 E2B IT', repo: 'unsloth/gemma-4-E2B-it-GGUF', file: 'gemma-4-E2B-it-Q4_K_M.gguf', compatibleSince: '0.2.3' },
      { label: 'Gemma 4 E4B IT', repo: 'unsloth/gemma-4-E4B-it-GGUF', file: 'gemma-4-E4B-it-Q4_K_M.gguf', compatibleSince: '0.2.3' },
    ],
  },
];

export const RELEASE_GROUPS: readonly ReleaseGroup[] = PUBLISHED.map((group) => ({ ...group, models: group.models.map(withAgentContext) }));

export interface ReleaseChoice extends ReleaseModel {
  readonly backend: string;
  readonly version: string;
  readonly group: string;
}

export function releaseChoices(os: string | undefined, engine: string | null): ReleaseChoice[] {
  return RELEASE_GROUPS.filter((group) => (!group.linuxOnly || os === 'linux') && (engine === null || group.backend === engine)).flatMap((group) => {
    const version = (os === 'windows' ? group.windowsVersion : undefined) ?? group.version;
    return group.models.map((model) => ({ ...model, ...(os === 'windows' && model.windowsCompatibleSince ? { compatibleSince: model.windowsCompatibleSince } : {}), backend: group.backend, version, group: group.name + ' ' + version }));
  });
}

/** Prefer a reviewed engine that is already installed when an ordinary search has no engine selection. */
export function reviewedRelease(repo: string | undefined, file: string | null, engine: string | null, runtimes: readonly RuntimeRegistration[], os?: string): ReleaseChoice | null {
  if (!repo || !file) return null;
  const choices = releaseChoices(os, engine).filter((choice) => choice.reviewedShards &&
    choice.repo.toLowerCase() === repo.toLowerCase() && choice.file === file);
  return choices.find((choice) => releaseRuntimes(runtimes, choice).length > 0) ?? choices[0] ?? null;
}

/** Match the live listing to the files reviewed for this model and engine. Downloads then
 * verify the bytes against those same digests, including every part of a split model. */
export function artifactReview(release: ReleaseChoice | null, repo: string | undefined, file: HubFile | null): 'matched' | 'changed' | null {
  const expected = release?.reviewedShards;
  if (!release || !expected || !file || release.repo.toLowerCase() !== repo?.toLowerCase() || release.file !== file.path) return null;
  const actual = file.parts.length === 0 ? [file.sha256] : file.parts.map((part) => part.sha256);
  return expected.length > 0 && expected.length === actual.length && expected.every((digest, i) => digest === actual[i])
    ? 'matched' : 'changed';
}

/** Build numbers and stable semantic releases can be ordered; a source revision cannot. */
function releaseNumber(version: string): number[] | null {
  const build = /^b(\d+)$/u.exec(version);
  if (build !== null) return [Number(build[1])];
  const stable = /^(\d+)\.(\d+)\.(\d+)(?:-poly\.(\d+))?(?:\+[a-zA-Z0-9.-]+)?$/u.exec(version);
  return stable === null ? null : [Number(stable[1]), Number(stable[2]), Number(stable[3]), Number(stable[4] ?? 0)];
}

/** Whether `version` is at least `minimum`. Two versions that cannot be ordered hold nothing back:
 * the engine itself says so when it cannot run a model. */
function includesRelease(version: string, minimum: string): boolean {
  if (version === minimum) return true;
  const installed = releaseNumber(version);
  const needed = releaseNumber(minimum);
  if (needed === null || installed?.length !== needed.length) return true;
  for (const [i, part] of needed.entries()) {
    const difference = (installed[i] ?? 0) - part;
    if (difference !== 0) return difference > 0;
  }
  return true;
}

/** Prefer the release whose files were checked when another version is installed alongside it. */
export function releaseRuntimes(runtimes: readonly RuntimeRegistration[], choice: ReleaseChoice): RuntimeRegistration[] {
  const compatible = runtimes.filter((runtime) => runtime.backend === choice.backend && (runtime.version === choice.version || includesRelease(runtime.version, choice.compatibleSince ?? choice.version)));
  return compatible.sort((a, b) => Number(b.version === choice.version) - Number(a.version === choice.version));
}

/** Apply a pack's settings only to the matching backend and published repository/file pair. */
export function releaseDefaults(backend: string, repo: string | undefined, file: string) {
  const group = RELEASE_GROUPS.find((candidate) => candidate.backend === backend);
  return group?.models.find((model) => model.repo.toLowerCase() === repo?.toLowerCase() && model.file === file)?.defaults;
}
