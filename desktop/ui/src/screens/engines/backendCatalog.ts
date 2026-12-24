// Model files described by the pinned engine releases. A target opens a verified Hub listing;
// an existing setup pair identifies the preparation or whole-folder workflow where available.
import { VLLM_RELEASES } from '../models/vllmReleases.ts';
import { basaltInklingPacks } from '../huggingface/basaltInkling.ts';
import { qwen4GgufQuants, qwen4PolyQuants, qwen4Shard, releaseChoices, strata023, type ReleaseChoice } from '../huggingface/releaseModels.ts';

export type CatalogProvenance = 'upstream-default' | 'upstream-option' | 'community' | 'project';

export interface BackendCatalogEntry {
  readonly label: string;
  readonly quant: string;
  readonly source: string;
  readonly provenance: CatalogProvenance;
  readonly target: { readonly repo: string; readonly file: string; readonly release: ReleaseChoice };
  readonly route?: 'vllm' | 'folder' | 'pair';
  readonly pairId?: string;
}

interface FileChoice {
  readonly quant: string;
  readonly file: string;
  readonly provenance: CatalogProvenance;
  readonly pairId?: string;
}

interface ModelFiles {
  readonly label: string;
  readonly repo: string;
  readonly source: string;
  readonly files: readonly FileChoice[];
  readonly linuxOnly?: boolean;
  readonly windowsOnly?: boolean;
  readonly route?: BackendCatalogEntry['route'];
  readonly windowsSource?: string;
  readonly compatibleSince?: string;
  readonly windowsCompatibleSince?: string;
}

const basalt = 'https://github.com/jesdga95/basalt/blob/v0.11.0';
const strata = 'https://github.com/Niko1221/Strata/blob/v0.2.41/docs/MODELS.md';
const poly = 'https://github.com/simplexai-labs/PolyStrata/blob/v0.2.20-poly.17';
const ninfer = 'https://github.com/Neroued/ninfer/blob/06013e643f84b02ed73b3b01a21ff26dfb3aa224/README.md#get-weights';
const ninferWindows = 'https://github.com/natpate/ninfer-windows/blob/v0.9.1/README.md';
const llama = 'https://github.com/ggml-org/llama.cpp/releases/tag/b13677';
const freeToken = 'https://github.com/FlashML-org/FreeToken/blob/v0.2.5/docs/models.md';
const vllm = 'https://github.com/vllm-project/vllm/blob/v0.35.0/docs/models/supported_models.md';

function file(quant: string, name: string, provenance: CatalogProvenance = 'upstream-option', pairId?: string): FileChoice {
  return { quant, file: name, provenance, ...(pairId === undefined ? {} : { pairId }) };
}

const data: Readonly<Record<string, readonly ModelFiles[]>> = {
  'llama-cpp': [
    { label: 'Qwen4-35B-A3B', repo: 'ggml-org/Qwen4-35B-A3B-GGUF', source: 'https://huggingface.co/ggml-org/Qwen4-35B-A3B-GGUF', compatibleSince: 'b12977',
      files: [file('Q4_K_M', qwen4Shard('Q4_K_M'), 'upstream-default', 'qwen4-35b-a3b-q4-k-m'),
        file('Q8_0', qwen4Shard('Q8_0'), 'upstream-option', 'qwen4-35b-a3b-q8-0')] },
    { label: 'Mistral 5 Nano Preview', repo: 'ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF', compatibleSince: 'b13465',
      source: 'https://huggingface.co/ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF',
      files: [file('MXFP4', 'NemoChonk-Nano-95B-A7B-Preview-MXFP4.gguf', 'upstream-default', 'mistral-5-nano-mxfp4'),
        file('Q2_K', 'NemoChonk-Nano-95B-A7B-Preview-Q2_K.gguf', 'upstream-option', 'mistral-5-nano-q2-k')] },
    { label: 'Qwen3.5 0.8B', repo: 'ggml-org/Qwen3.5-0.8B-GGUF', compatibleSince: 'b12774', source: 'https://github.com/ggml-org/llama.cpp/blob/b13677/README.md#quick-start',
      files: ['Q4_0', 'Q8_0', 'BF16'].map((quant) => file(quant, `Qwen3.5-0.8B-${quant}.gguf`)) },
  ],
  basalt: [
    {
      label: 'Qwen4-35B-A3B', repo: 'jesdga/Qwen4-35B-A3B-Basalt', source: basalt + '/docs/models/qwen4-35b-a3b.md', compatibleSince: '0.7.1',
      files: [file('NVFP4', 'Qwen4-35B-A3B-NVFP4.basalt', 'upstream-default')] },
    {
      label: 'Mistral 5 Nano Preview', repo: 'jesdga/Mistral-5-Nano-Basalt', source: basalt + '/docs/models/mistral5.md', compatibleSince: '0.9.0',
      files: [file('MXFP4', 'Mistral-5-Nano-Preview-MXFP4.basalt', 'upstream-default', 'mistral-5-nano-basalt')] },
    {
      label: 'Qwen3.8 Flash-Next', repo: 'jesdga/Qwen3.8-Flash-Next-Basalt', source: basalt + '/docs/models/qwen38-flash-next.md', compatibleSince: '0.6.0',
      files: [
        file('NVFP4-DQ6_K', 'Qwen3.8-FN-NVFP4-DQ6_K.basalt', 'upstream-default', 'qwen38-flash-next-basalt'),
        ...['NVFP4-DQ8', 'Q8_0', 'UD-IQ1_M', 'UD-IQ1_S', 'UD-IQ2_XS', 'UD-IQ3_XXS', 'UD-IQ4_XS', 'UD-Q4_K_XL', 'UD-Q5_K_XL', 'UD-Q6_K_XL']
          .map((q) => file(q, `Qwen3.8-FN-${q}.basalt`)),
      ],
    },
    { label: 'DeepSeek V4.1 Flash 1017', repo: 'jesdga/DeepSeek-V4.1-Flash-1017-Basalt', source: basalt + '/docs/models/deepseek41.md', compatibleSince: '0.6.0',
      files: ['UD-IQ1_M', 'UD-IQ2_XXS', 'NVFP4'].map((q, index) => file(q, `DeepSeek-V4.1-Flash-1017-${q}.basalt`, index === 0 ? 'upstream-default' : 'upstream-option')) },
    { label: 'Qwen3.6-35B-A3B', repo: 'jesdga/Qwen3.6-35B-A3B-Basalt', source: basalt + '/docs/models/qwen36-35b-a3b.md',
      files: [file('NVFP4', 'Qwen3.6-35B-A3B-NVFP4.basalt', 'upstream-default')] },
    { label: 'Qwen3.8 27B', repo: 'jesdga/Qwen3.8-27B-Basalt', source: basalt + '/docs/models/qwen38-27b.md',
      files: [file('QUASAR NVFP4', 'Qwen3.8-27B-QUASAR-NVFP4.basalt', 'upstream-default', 'qwen38-27b-basalt')] },
    { label: 'Hy4-Flash', repo: 'jesdga/Hy4-flash-Basalt', source: basalt + '/docs/models/hy4-flash.md', compatibleSince: '0.6.0',
      files: [file('NVFP4', 'Hy4-flash-NVFP4.basalt', 'upstream-default')] },
    ...basaltInklingPacks.map((pack) => ({
      label: pack.label, repo: pack.repo, source: pack.source,
      files: [file(pack.quant, pack.file, pack.provenance)],
    })),
    { label: 'Gemma 4 12B IT', repo: 'jesdga/Gemma-4-Basalt', source: basalt + '/docs/models/gemma4.md',
      files: [file('FP8', 'Gemma-4-12B-it-F8.basalt', 'upstream-default')] },
    { label: 'Gemma 4 26B A4B IT', repo: 'jesdga/Gemma-4-Basalt', source: basalt + '/docs/models/gemma4.md',
      files: [file('NVFP4 / FP8', 'Gemma-4-26B-A4B-it-NVFP4-F8.basalt', 'upstream-default')] },
    { label: 'Gemma 4 31B IT', repo: 'jesdga/Gemma-4-Basalt', source: basalt + '/docs/models/gemma4.md',
      files: [file('NVFP4 / FP8', 'Gemma-4-31B-it-NVFP4-F8.basalt', 'upstream-default')] },
    // The guide links this file; its model card explicitly identifies it as a community conversion.
    { label: 'ERNIE 5.5 Flash Preview', repo: 'florian862-art/ERNIE-5.5-Flash-Preview-Basalt', source: basalt + '/docs/models/ernie55.md',
      files: [file('MXFP4', 'ERNIE-5.5-Flash-Preview-MXFP4.basalt', 'community')] },
  ],
  strata: [
    { label: 'Qwen4-35B-A3B', repo: 'strata-engine/Qwen4-35B-A3B-Strata', source: 'https://huggingface.co/strata-engine/Qwen4-35B-A3B-Strata#pick-your-pack', route: 'pair', compatibleSince: '0.1.73',
      files: ['Compact', 'Balanced', 'Ultra'].map((tier) => file(tier, `Qwen4-35B-A3B-${tier}.strata`, 'upstream-option', 'qwen4-strata-' + tier.toLowerCase())) },
    { label: 'Mistral 5 Nano Preview', repo: 'strata-engine/NemoChonk-Nano-95B-A7B-Preview-Strata', source: 'https://huggingface.co/strata-engine/NemoChonk-Nano-95B-A7B-Preview-Strata', compatibleSince: '0.1.85',
      files: ['Compact', 'Ultra'].map((tier) => file(tier, `NemoChonk-Nano-95B-A7B-${tier}.strata`)) },
    { ...strata023, label: 'Qwen3.8 Flash-Next', repo: 'ISTA-DASLab/Qwen3.8-Flash-Next-GSQ-RCO-GGUF', source: strata + '#pick-by-memory',
      files: ['Q2_0', 'IQ2_XS', 'IQ3_XXS', 'IQ3_S'].map((q) => file(q, `${q}/Qwen3.8-Flash-Next-GSQ-RCO-${q}-00001-of-00002.gguf`, 'upstream-default')) },
    { ...strata023, label: 'Qwen3.8 Flash-Next Coder', repo: 'ISTA-DASLab/Qwen3.8-Flash-Next-GSQ-RCO-Coder-GGUF', source: strata + '#coder',
      files: [file('IQ1_M', 'IQ1_M/Qwen3.8-Flash-Next-GSQ-RCO-IQ1_M-00001-of-00002.gguf', 'upstream-default')] },
    { ...strata023, label: 'Swift 1.5', repo: 'ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF', source: strata + '#swift-15',
      files: ['IQ2_XS', 'IQ3_XXS', 'IQ3_S'].map((q) => file(q, `Swift-Qwen3.8-Flash-Next-GSQ-RCO-${q}-00001-of-00002.gguf`, 'upstream-option', 'strata-swift-1-5-' + q.toLowerCase().replaceAll('_', '-'))) },
    { ...strata023, label: 'Qwen3.8 Flash-Next', repo: 'unsloth/Qwen3.8-Flash-Next-GGUF', source: strata + '#unsloth-ud-iq4_xs',
      files: [
        file('UD-IQ4_XS', 'UD-IQ4_XS/Qwen3.8-Flash-Next-UD-IQ4_XS-00001-of-00004.gguf', 'upstream-option', 'strata-unsloth-ud-iq4-xs'),
        ...['UD-IQ1_M', 'UD-IQ2_XS', 'UD-Q2_0'].map((q) => file(q, `${q}/Qwen3.8-Flash-Next-${q}-00001-of-00003.gguf`)),
        ...['UD-IQ3_XXS', 'UD-Q2_K_XL', 'UD-Q3_K_XL', 'UD-Q4_K_XL'].map((q) => file(q, `${q}/Qwen3.8-Flash-Next-${q}-00001-of-00004.gguf`)),
        ...['UD-Q5_K_XL', 'UD-Q6_K_XL', 'Q8_0'].map((q) => file(q, `${q}/Qwen3.8-Flash-Next-${q}-00001-of-00006.gguf`)),
      ] },
    { ...strata023, label: 'Inkling 2 Mini', repo: 'strata-engine/Inkling-2-Mini-Strata', source: strata + '#inkling-2-mini', files: [
      file('SQ-20 v2', 'Inkling-2-Mini-SQv2-20.strata', 'upstream-default'), file('SQ-15', 'Inkling-2-Mini-SQ-15.strata'), file('SQ-10', 'Inkling-2-Mini-SQ-10.strata'),
    ] },
    { ...strata023, label: 'Inkling 2 Mini', repo: 'ISTA-DASLab/Inkling-2-Mini-GSQ-RCO-GGUF', source: strata + '#inkling-2-mini', files: [file('GSQ-RCO IQ3_S', 'Inkling-2-Mini-GSQ-RCO-IQ3_S.gguf')] },
    { ...strata023, label: 'Inkling 2 Mini', repo: 'unsloth/Inkling-2-Mini-GGUF', source: strata + '#inkling-2-mini', files: [file('UD-Q4_K_XL', 'Inkling-2-Mini-UD-Q4_K_XL.gguf')] },
  ],
  polystrata: [
    { label: 'Qwen4-35B-A3B', repo: 'unsloth/Qwen4-35B-A3B-GGUF', source: 'https://github.com/simplexai-labs/PolyStrata/blob/v0.2.20-poly.17/docs/models/qwen4.md', compatibleSince: '0.2.20-poly.10',
      files: qwen4PolyQuants.map((q) =>
        file(q, qwen4Shard(q), q === 'UD-Q4_K_XL' ? 'upstream-default' : 'upstream-option')) },
    { label: 'GLM 5.3 Flash', repo: 'neuralll/GLM-5.3-Flash-GSQ-RCO-3.0bit-Q4Kattn-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/glm.md', linuxOnly: true, files: [
      file('3.0BIT', 'GLM-5.3-Flash-GSQ-RCO-3.0bit-q4kattn.gguf', 'upstream-default'),
    ] },
    { label: 'GLM 5.3 Flash', repo: 'unsloth/GLM-5.3-Flash-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/glm.md', linuxOnly: true, files: [
      file('UD-IQ2_XXS', 'UD-IQ2_XXS/GLM-5.3-Flash-UD-IQ2_XXS-00001-of-00004.gguf'),
    ] },
    { label: 'GLM 5.3 Flash', repo: 'patrickbdevaney/GLM-5.3-Flash-REAP50-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/glm.md', linuxOnly: true, files: [
      file('REAP50-Q3_K_M', 'GLM-5.3-Flash-REAP50-Q3_K_M.gguf'),
    ] },
    { label: 'DeepSeek V4 Flash', repo: 'unsloth/DeepSeek-V4-Flash-0731-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/deepseek.md', linuxOnly: true, files: [
      file('UD-IQ2_XXS', 'UD-IQ2_XXS/DeepSeek-V4-Flash-0731-UD-IQ2_XXS-00001-of-00003.gguf', 'upstream-default'),
    ] },
    { label: 'LFM2.5-24B-A2B', repo: 'unsloth/LFM2.5-24B-A2B-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/lfm25.md', files: [
      file('UD-Q4_K_XL', 'LFM2.5-24B-A2B-UD-Q4_K_XL.gguf', 'upstream-default'),
      file('UD-Q3_K_XL', 'LFM2.5-24B-A2B-UD-Q3_K_XL.gguf'),
      file('UD-Q6_K_XL', 'LFM2.5-24B-A2B-UD-Q6_K_XL.gguf'),
      file('Q8_0', 'LFM2.5-24B-A2B-Q8_0.gguf'),
    ] },
    { label: 'LFM2.5-24B-A2B', repo: 'LiquidAI/LFM2.5-24B-A2B-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/lfm25.md', files: [
      file('QAD-Q4_0', 'LFM2.5-24B-A2B-QAD-Q4_0.gguf'),
    ] },
    { label: 'Inkling 2 Mini', repo: 'unsloth/Inkling-2-Mini-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/inkling.md', files: [
      file('UD-Q4_K_XL', 'Inkling-2-Mini-UD-Q4_K_XL.gguf', 'upstream-default'),
      file('UD-Q3_K_XL', 'Inkling-2-Mini-UD-Q3_K_XL.gguf'),
      file('UD-Q2_K_XL', 'Inkling-2-Mini-UD-Q2_K_XL.gguf'),
    ] },
    { label: 'Flint 40B-A2.5B', repo: 'unsloth/flint-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/flint.md', files: [
      file('UD-Q4_K_XL', 'flint-UD-Q4_K_XL.gguf', 'upstream-default'),
      file('UD-Q3_K_XL', 'flint-UD-Q3_K_XL.gguf'),
      file('UD-Q6_K_XL', 'flint-UD-Q6_K_XL.gguf'),
      file('Q8_0', 'flint-Q8_0.gguf'),
    ] },
    { label: 'Kolibri 1', repo: 'Hob-forge/Kolibri-1-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/kolibri.md', files: [
      file('Q4_K_M', 'Kolibri-1-Q4_K_M.gguf', 'upstream-default'),
      file('Q2_K', 'Kolibri-1-Q2_K.gguf'),
      file('Q3_K_M', 'Kolibri-1-Q3_K_M.gguf'),
    ] },
    { label: 'Groot 19B-A3B 261023', repo: 'bartowski/GrootTeam_Groot-19B-A3B-261023-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/groot.md', files: [
      file('Q4_K_M', 'GrootTeam_Groot-19B-A3B-261023-Q4_K_M.gguf', 'upstream-default'),
      file('Q6_K', 'GrootTeam_Groot-19B-A3B-261023-Q6_K.gguf'),
      file('Q8_0', 'GrootTeam_Groot-19B-A3B-261023-Q8_0.gguf'),
    ] },
    { label: 'Qwen3.6-35B-A3B', repo: 'unsloth/Qwen3.6-35B-A3B-MTP-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/qwen36.md', files: [
      file('UD-Q3_K_M', 'Qwen3.6-35B-A3B-UD-Q3_K_M.gguf', 'upstream-default'),
      file('UD-Q2_K_XL', 'Qwen3.6-35B-A3B-UD-Q2_K_XL.gguf'),
      file('UD-Q4_K_M', 'Qwen3.6-35B-A3B-UD-Q4_K_M.gguf'),
    ] },
    { label: 'Clover-35B-A3B-Preview', repo: 'maternion/Clover-35B-A3B-Preview-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/clover.md', files: [
      file('Q3_K_M', 'Diffuspace-Clover-35B-A3B-Preview-Q3_K_M.gguf', 'upstream-default'),
      file('Q4_K_M', 'Diffuspace-Clover-35B-A3B-Preview-Q4_K_M.gguf'),
    ] },
    { label: 'Clover-35B-A3B-Preview', repo: 'IsValorum/Clover-35B-A3B-Preview-APEX-I-NanoPlus-V2.1-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/clover.md', files: [
      file('APEX-I-NANOPLUS', 'Clover-35B-A3B-Preview.APEX-I-NanoPlus-V2.1.gguf'),
    ] },
    { label: 'Ornith 1.5 35B-A3B', repo: 'mudler/Ornith-1.5-35B-A3B-APEX-MTP-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/ornith.md', files: [
      file('APEX-I-COMPACT', 'Ornith-1.5-35B-A3B-APEX-MTP-I-Compact.gguf', 'upstream-default'),
      file('APEX-I-MINI', 'Ornith-1.5-35B-A3B-APEX-MTP-I-Mini.gguf'),
      file('APEX-I-QUALITY', 'Ornith-1.5-35B-A3B-APEX-MTP-I-Quality.gguf'),
    ] },
    { label: 'Gemma 4 26B-A4B', repo: 'unsloth/gemma-4-26B-A4B-it-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/gemma4.md', files: [
      file('UD-Q3_K_M', 'gemma-4-26B-A4B-it-UD-Q3_K_M.gguf', 'upstream-default'),
      file('UD-Q2_K_XL', 'gemma-4-26B-A4B-it-UD-Q2_K_XL.gguf'),
      file('UD-Q4_K_M', 'gemma-4-26B-A4B-it-UD-Q4_K_M.gguf'),
    ] },
    { label: 'Gemma 4 26B-A4B', repo: 'unsloth/gemma-4-26B-A4B-it-qat-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/gemma4.md', files: [
      file('QAT-UD-Q4_K_XL', 'gemma-4-26B-A4B-it-qat-UD-Q4_K_XL.gguf'),
    ] },
    { label: 'Tiel Coder 35B-A3B', repo: 'peculiar-ragdoll/Tiel-Coder-35B-A3B-GGUF-MTP', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/tiel.md', files: [
      file('UD-Q3_K_XL', 'Tiel-Coder-35B-A3B-MTP-UD-Q3_K_XL.gguf', 'upstream-default'),
      file('UD-IQ3_XXS', 'Tiel-Coder-35B-A3B-MTP-UD-IQ3_XXS.gguf'),
      file('UD-Q4_K_XL', 'Tiel-Coder-35B-A3B-MTP-UD-Q4_K_XL.gguf'),
    ] },
    { label: 'MiniCPM-V 4.7 35B-A3B', repo: 'openbmb/MiniCPM-V-4.7-35B-A3B-gguf', compatibleSince: '0.2.20-poly.6', source: poly + '/docs/models/minicpmv.md', files: [
      file('Q4_K_M', 'MiniCPM-V-4_7-35B-A3B-Q4_K_M.gguf', 'upstream-default'),
      file('mix_q3gud_im', 'MiniCPM-V-4_7-35B-A3B-mix_q3gud_im.gguf'),
      file('Q6_K', 'MiniCPM-V-4_7-35B-A3B-Q6_K.gguf'),
    ] },
    { label: 'Ornith 1.5 122B', repo: 'unsloth/Ornith-1.5-122B-GGUF', compatibleSince: '0.2.20-poly.6', source: poly + '/terminal/setup.py', files: [
      file('UD-Q3_K_XL', 'UD-Q3_K_XL/Ornith-1.5-122B-UD-Q3_K_XL-00001-of-00003.gguf'),
      file('UD-Q2_K_XL', 'Ornith-1.5-122B-UD-Q2_K_XL.gguf'),
      file('UD-IQ3_XXS', 'Ornith-1.5-122B-UD-IQ3_XXS.gguf'),
      file('UD-Q4_K_XL', 'UD-Q4_K_XL/Ornith-1.5-122B-UD-Q4_K_XL-00001-of-00003.gguf'),
      file('Q8_0', 'Q8_0/Ornith-1.5-122B-Q8_0-00001-of-00004.gguf'),
    ] },
  ],
  ninfer: [
    { label: 'Qwen4-35B-A3B', repo: 'neroued/Qwen4-35B-A3B-NInfer', source: 'https://github.com/Neroued/ninfer/blob/06013e643f84b02ed73b3b01a21ff26dfb3aa224/examples/configs/rtx5090-qwen4-35b-a3b.toml', compatibleSince: '22fefbb', linuxOnly: true,
      files: [file('NVFP4 / FP8 / NF4 PLE', 'qwen4_35b_a3b.ninfer', 'upstream-default')] },
    { label: 'Inkling 2 Mini', repo: 'neroued/Inkling-2-Mini-NInfer', compatibleSince: '22c225b', source: ninfer, linuxOnly: true,
      files: [file('NVFP4_MUL / MXFP8', 'inkling2_mini.ninfer', 'upstream-option')] },
    { label: 'Qwen3.6-27B', repo: 'neroued/Qwen3.6-27B-NInfer', compatibleSince: '22c225b', source: ninfer, windowsSource: ninferWindows, files: [
      file('GROUPWISE-INT', 'qwen3_6_27b.ninfer'),
    ] },
    { label: 'Qwen3.6-27B', repo: 'neroued/Qwen3.6-27B-nvfp4-NInfer', compatibleSince: '22c225b', source: ninfer, windowsSource: ninferWindows, files: [
      file('NVFP4', 'qwen3_6_27b_nvfp4.ninfer'),
    ] },
    { label: 'Qwen3.8-27B', repo: 'neroued/Qwen3.8-27B-NInfer', compatibleSince: '22c225b', source: ninfer, windowsSource: ninferWindows, files: [
      file('GROUPWISE-INT', 'qwen3_8_27b.ninfer'),
    ] },
    { label: 'Qwen3.8-27B', repo: 'neroued/Qwen3.8-27B-nvfp4-NInfer', compatibleSince: '22c225b', source: ninfer, windowsSource: ninferWindows, files: [
      file('NVFP4', 'qwen3_8_27b_nvfp4.ninfer'),
    ] },
    { label: 'Qwen3.6-35B-A3B', repo: 'neroued/Qwen3.6-35B-A3B-NInfer', compatibleSince: '22c225b', source: ninfer, windowsSource: ninferWindows, files: [
      file('GROUPWISE-INT', 'qwen3_6_35b_a3b.ninfer'),
    ] },
    { label: 'Qwen3.8-27B', repo: 'cometkim/Qwen3.8-27B-nvfp4full-NInfer', compatibleSince: '22c225b', source: ninferWindows, windowsOnly: true,
      files: [file('NVFP4FULL', 'qwen3_8_27b_nvfp4full.ninfer', 'community')] },
  ],
  edge0: [
    ...['145', '120'].flatMap((size) => ['Q3_K', 'NVFP4'].map((quant): ModelFiles => ({
      label: `Edge0 ${size}B`, repo: `Edge0/Edge0-${size}B-${quant === 'Q3_K' ? 'q3k' : quant}`,
      route: 'folder', source: 'https://github.com/Edge0-AI/Edge0/blob/v0.3.2/docs/models/edge0-145b.md',
      windowsSource: 'https://github.com/Edge0-AI/Edge0/blob/v0.3.1/docs/models/edge0-145b.md',
      files: [file(quant, 'experts.bin', 'upstream-option', size === '145' && quant === 'Q3_K' ? 'edge0-145b-q3k' : undefined)],
    }))),
  ],
  freetoken: [
    { label: 'Qwen4-35B-A3B', repo: 'ggml-org/Qwen4-35B-A3B-GGUF', source: 'https://github.com/FlashML-org/FreeToken/blob/v0.2.5/docs/models.md', compatibleSince: '0.2.4',
      files: qwen4GgufQuants.map((q) => file(q, qwen4Shard(q))) },
    { label: 'Flint 40B-A2.5B', repo: 'RecursiveSI/flint-nvfp4-gguf', compatibleSince: '0.2.3', source: freeToken, files: [file('NVFP4', 'flint-nvfp4.gguf')] },
    { label: 'Ripple 65B Preview', repo: 'AtomicChat/Ripple-65B-Preview-GGUF', compatibleSince: '0.2.3', source: freeToken,
      files: [file('Q4_K_M', 'Ripple-65B-Preview-Q4_K_M.gguf'), file('Q8_0', 'Ripple-65B-Preview-Q8_0-00001-of-00002.gguf')] },
    { label: 'DeepSeek V4.1 Flash 1017', repo: 'unsloth/DeepSeek-V4.1-Flash-1017-GGUF', compatibleSince: '0.2.3', source: freeToken + '#notes',
      files: [
        file('UD-IQ1_M', 'UD-IQ1_M/DeepSeek-V4.1-Flash-1017-UD-IQ1_M-00001-of-00005.gguf'),
        file('UD-IQ2_XXS', 'UD-IQ2_XXS/DeepSeek-V4.1-Flash-1017-UD-IQ2_XXS-00001-of-00006.gguf'),
      ] },
    { label: 'Qwen3 4B', repo: 'Qwen/Qwen3-4B', compatibleSince: '0.2.3', source: freeToken, route: 'pair', linuxOnly: true,
      files: [file('BF16', 'model-00001-of-00003.safetensors', 'project', 'qwen3-4b-freetoken')] },
  ],
  vllm: [
    ...VLLM_RELEASES.map((model): ModelFiles => ({
      label: model.label, repo: model.value, source: vllm, route: 'vllm',
      files: [file(({ 'MiniMaxAI/MiniMax-M3.1-Flash': 'MXFP8', 'mistralai/Mistral-Large-4-1T-A52B': 'FP8' } as Readonly<Record<string, string>>)[model.value] ?? 'BF16', '')],
    })),
    { label: 'Qwen3 4B', repo: 'Qwen/Qwen3-4B', source: vllm, route: 'vllm', files: [file('BF16', '', 'project', 'qwen3-4b-vllm')] },
  ],
};

const versions: Readonly<Record<string, readonly [string, string, string?]>> = {
  basalt: ['Basalt', '0.11.0'], strata: ['Strata', '0.1.93'],
  polystrata: ['PolyStrata', '0.2.20-poly.17'], ninfer: ['NInfer', '06013e6', '0.9.1'], edge0: ['Edge0', '0.3.2', '0.3.1'],
  vllm: ['vLLM', '0.35.0', '0.34.0'], freetoken: ['FreeToken', '0.2.5', '0.2.5+g8a920adc1'], 'llama-cpp': ['llama.cpp', 'b13677'],
};

/** PolyStrata's default is UD-Q4_K_XL. Its Qwen4 guide names smaller choices below 32 GB RAM. */
export function preferredQuant(entries: readonly BackendCatalogEntry[], ramBytes: number | null): BackendCatalogEntry | undefined {
  const first = entries[0];
  if (first?.target.release.backend === 'polystrata' && first.target.repo === 'unsloth/Qwen4-35B-A3B-GGUF' && ramBytes) {
    const target = ramBytes >= 32e9 ? 'UD-Q4_K_XL' : ramBytes >= 24e9 ? 'UD-Q3_K_XL' : ramBytes >= 20e9 ? 'UD-Q2_K_XL' : 'UD-IQ2_XS';
    const available = entries.find((entry) => entry.quant === target);
    if (available) return available;
  }
  return entries.find((entry) => entry.provenance === 'upstream-default') ?? first;
}

function released(choice: ReleaseChoice): BackendCatalogEntry {
  // These two groups also have publisher-supported formats. A file converted by a third party
  // stays a community choice unless the engine's own guide names it in the catalog above.
  const source = choice.source ?? (choice.backend === 'freetoken' ? freeToken : llama);
  const provenance = choice.repo.startsWith('KRAFTON/') ? 'project' : 'community';
  const quant = choice.label.split(' · ')[1] ?? /(UD-Q4_K_XL|Q4_K_M|NVFP4)(?:-00001-of-\d+)?\.gguf$/i.exec(choice.file)?.[1] ?? 'Native';
  return { label: choice.label.split(' · ')[0] ?? choice.label, quant, source, provenance, target: { repo: choice.repo, file: choice.file, release: choice } };
}

// The measured pairs in pairs/measured/ also run on these earlier engine releases.
const qualifiedPairs: Readonly<Record<string, string>> = {
  'qwen38-flash-next-basalt': '0.4.1',
  'qwen38-27b-basalt': '0.4.1',
  'strata-swift-1-5-iq3-s': '0.1.57',
  'strata-swift-1-5-iq3-xxs': '0.1.57',
  'strata-unsloth-ud-iq4-xs': '0.1.57',
};

export function backendCatalog(backend: string, os: string | undefined): BackendCatalogEntry[] {
  const config = versions[backend];
  if (config === undefined) return [];
  const [name, linux, windows] = config;
  const version = os === 'windows' ? windows ?? linux : linux;
  const releases = releaseChoices(os, backend);
  const entries = (data[backend] ?? []).filter((model) => (!model.linuxOnly || os === 'linux') && (!model.windowsOnly || os === 'windows')).flatMap((model) =>
    model.files.map((artifact): BackendCatalogEntry => ({
      label: model.label, quant: artifact.quant, provenance: artifact.provenance, source: (os === 'windows' ? model.windowsSource : undefined) ?? model.source,
      ...(model.route === undefined ? {} : { route: model.route }),
      ...(artifact.pairId === undefined ? {} : { pairId: artifact.pairId }),
      target: { repo: model.repo, file: artifact.file, release: releases.find((r) => r.repo === model.repo && r.file === artifact.file)
        ?? { backend, group: name + ' ' + version, version, label: model.label, repo: model.repo, file: artifact.file,
          ...(model.compatibleSince ? { compatibleSince: os === 'windows' ? model.windowsCompatibleSince ?? model.compatibleSince : model.compatibleSince } : {}),
          ...(artifact.pairId && qualifiedPairs[artifact.pairId] ? { compatibleSince: qualifiedPairs[artifact.pairId] } : {}) } },
    })),
  );
  return [...entries, ...releases.filter((release) => !entries.some((entry) => entry.target.repo === release.repo && entry.target.file === release.file)).map(released)];
}
