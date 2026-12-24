// The abliterated and uncensored editions of Qwen4-35B-A3B, Mistral 5 Nano Preview and Muse 1.5
// Glimmer beside the makers' own, for each engine that reads the published file as it is.
import type { ReleaseModel } from './releaseModels.ts';

type Quant = readonly [quant: string, file: string];

function edition(label: string, repo: string, compatibleSince: string, quants: readonly Quant[]): ReleaseModel[] {
  return quants.map(([quant, file]) => ({ label: `${label} · ${quant}`, repo, file, compatibleSince }));
}

/** Two-shard Qwen4 files with the lookup table alone in the second one: what Strata takes too. */
export function qwen4Editions(since: string): ReleaseModel[] {
  return [
    ...edition('Qwen4-35B-A3B Abliterated', 'SC117/Qwen4-35B-A3B-abliterated-UD-GGUF', since,
      ['UD-Q4_K_XL', 'UD-IQ4_XS', 'UD-IQ2_XS'].map((q) => [q, `${q}/Qwen4-35B-A3B-abliterated-${q}-00001-of-00002.gguf`])),
    ...edition('Qwen4-35B-A3B Uncensored', 'AtomicChat/Qwen4-35B-A3B-Uncensored-GGUF', since,
      ['Q4_K_M', 'IQ4_XS', 'IQ2_XS'].map((q) => [`AD-${q}`, `Qwen4-35B-A3B-Uncensored-AD-${q}-00001-of-00002.gguf`])),
  ];
}

export function museEditions(since: string): ReleaseModel[] {
  return [
    ...edition('Muse 1.5 Glimmer', 'unsloth/Muse-Glimmer-1.5-30B-GGUF', since,
      ['UD-Q4_K_XL', 'UD-IQ4_XS', 'UD-IQ2_M'].map((q) => [q, `Muse-Glimmer-1.5-30B-${q}.gguf`])),
    ...edition('Muse 1.5 Glimmer Abliterated', 'mrfakename/Muse-Glimmer-1.5-30B-abliterated-GGUF', since,
      ['INT4-Q4_K', 'Q4_K_M', 'Q6_K'].map((q) => [q, `Muse-Glimmer-1.5-30B-abliterated-${q}.gguf`])),
    ...edition('Muse 1.5 Glimmer Uncensored', 'AtomicChat/Muse-Glimmer-1.5-30B-Uncensored-GGUF', since,
      ['Q4_K_M', 'IQ4_XS', 'IQ2_M'].map((q) => [q, `Muse-Glimmer-1.5-30B-Uncensored-${q}.gguf`])),
  ];
}

export function mistralEditions(since: string): ReleaseModel[] {
  const uncensored = 'NemoChonk-Nano-95B-A7B-Preview-Uncensored';
  return [
    ...edition('Mistral 5 Nano Preview Abliterated', 'grokked-it/Mistral-5-Nano-95B-A7B-Preview-abliterated-GGUF', since,
      ['MXFP4-Q8_0', 'IQ3_M'].map((q) => [q, `Mistral-5-Nano-95B-A7B-abliterated-${q}.gguf`])),
    ...edition('Mistral 5 Nano Preview Uncensored', 'AtomicChat/NemoChonk-Nano-95B-A7B-Uncensored-GGUF', since, [
      ['MXFP4', `${uncensored}-MXFP4_MOE/${uncensored}-MXFP4_MOE-00001-of-00002.gguf`],
      ['IQ2_M', `${uncensored}-IQ2_M/${uncensored}-IQ2_M.gguf`],
    ]),
  ];
}

/** Strata's own packs: the installed Strata fetches their tokenizer and picture reader in its setup. */
export const mistralStrataPacks: readonly ReleaseModel[] = edition('Mistral 5 Nano Preview', 'strata-engine/NemoChonk-Nano-95B-A7B-Preview-Strata', '0.1.85',
  ['Compact', 'Ultra'].map((tier) => [tier, `NemoChonk-Nano-95B-A7B-${tier}.strata`]));

/** The Basalt packs of the same editions; an abliterated Muse pack is not published. */
export const basaltEditions: readonly ReleaseModel[] = [
  ...edition('Qwen4-35B-A3B Abliterated', 'SC117/Qwen4-35B-A3B-abliterated-Basalt', '0.7.1', [['NVFP4', 'Qwen4-35B-A3B-abliterated-NVFP4.basalt']]),
  ...edition('Qwen4-35B-A3B Uncensored', 'AtomicChat/Qwen4-35B-A3B-Uncensored-Basalt', '0.7.1', [['NVFP4', 'Qwen4-35B-A3B-Uncensored-1.8-NVFP4.basalt']]),
  ...edition('Mistral 5 Nano Preview Uncensored', 'samurai-hps/NemoChonk-Nano-95B-A7B-Uncensored-MXFP4-Basalt', '0.9.0', [['MXFP4', 'NemoChonk-Nano-95B-A7B-Uncensored-MXFP4-MTP.basalt']]),
  ...edition('Muse 1.5 Glimmer', 'jesdga/Muse-Glimmer-1.5-Basalt', '0.11.0', [['NVFP4', 'Muse-Glimmer-1.5-30B-NVFP4.basalt']]),
  ...edition('Muse 1.5 Glimmer Uncensored', 'pfrdn/Muse-Glimmer-1.5-30B-NVFP4-Uncensored-Basalt', '0.11.0', [['NVFP4', 'Muse-Glimmer-1.5-30B-NVFP4-Uncensored.basalt']]),
];
