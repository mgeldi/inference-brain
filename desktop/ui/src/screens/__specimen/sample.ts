// Sample data of the specimen: invented models, repos and numbers (the repository rule: synthetic
// fixtures only). Names and numbers are data, not copy, so they are not in the catalogs; the words
// around them are.

export const MODEL = {
  name: 'Qwen 3.6 35B-A3B',
  repo: 'unsloth/Qwen3.6-35B-A3B-GGUF',
  id: 'qwen3.6-35b-a3b',
  address: 'http://127.0.0.1:8081/v1',
  quant: 'Q4_K_XL',
} as const;

/** The mask a token field shows, and the canary the reveal returns (never a real key). */
export const TOKEN_MASK = 'ib_test_••••••••••••••••cdef';
export const TOKEN_CANARY = 'ib_test_0123456789abcdef0123456789abcdef';

/** A line through key points (index, value) with a deterministic jitter on top: the shape of a real run. */
function curve(length: number, keys: readonly (readonly [number, number])[], jitter: number, seed: number): readonly number[] {
  return Array.from({ length }, (_, index) => {
    const after = keys.findIndex(([at]) => at >= index);
    const upper = keys[after < 0 ? keys.length - 1 : after];
    const lower = keys[Math.max(0, after - 1)];
    if (upper === undefined || lower === undefined) return 0;
    const span = upper[0] - lower[0];
    const share = span === 0 ? 1 : (index - lower[0]) / span;
    const base = lower[1] + (upper[1] - lower[1]) * share;
    const noise = jitter * (0.6 * Math.sin(index * 1.7 + seed) + 0.4 * Math.sin(index * 4.3 + seed * 2.1));
    return Math.round((base + noise) * 10) / 10;
  });
}

/** A decode-speed history of 150 samples (five minutes at two seconds), tok/s. */
export const DECODE_HISTORY: readonly number[] = curve(
  150,
  [[0, 90], [12, 104], [28, 123], [42, 120], [52, 108], [58, 74], [63, 52], [68, 58], [75, 92], [82, 116], [90, 120], [100, 114], [112, 117], [124, 113], [136, 114], [144, 121], [149, 126]],
  6.5,
  1,
);

export const SLOT_HISTORY: readonly (readonly number[])[] = [
  curve(60, [[0, 96], [14, 112], [30, 100], [46, 114], [59, 122]], 6, 3),
  curve(60, [[0, 70], [20, 66], [40, 80], [59, 75]], 4, 7),
  curve(60, [[0, 52], [20, 58], [40, 66], [50, 62], [59, 59]], 3.5, 11),
];

export const SPARK_RISING: readonly number[] = curve(40, [[0, 62], [20, 78], [39, 118]], 7, 5);
export const SPARK_SETTLED: readonly number[] = curve(40, [[0, 38], [10, 76], [22, 88], [39, 96]], 3, 9);

export interface SampleRow {
  readonly id: string;
  readonly group: 'loaded' | 'onPc' | 'downloading';
  readonly name: string;
  readonly secondary: string;
  readonly state: 'ready' | 'stopped' | 'failed' | 'dl';
  readonly quant: string;
  readonly sizeGb: number;
  readonly engine: string;
  readonly gpuGb: number;
  readonly ramGb: number;
  readonly over?: boolean;
  readonly context: string;
  readonly fit: 'good' | 'half' | 'tight' | 'no';
  readonly progress?: number;
}

export const ROWS: readonly SampleRow[] = [
  {
    id: 'qwen',
    group: 'loaded',
    name: 'Qwen 3.6 35B-A3B',
    secondary: 'unsloth/Qwen3.6-35B-A3B-GGUF',
    state: 'ready',
    quant: 'Q4_K_XL',
    sizeGb: 21.4,
    engine: 'llama.cpp',
    gpuGb: 26.8,
    ramGb: 0,
    context: '200K',
    fit: 'good',
  },
  {
    id: 'gemma',
    group: 'onPc',
    name: 'Gemma 4 27B',
    secondary: 'unsloth/gemma-4-27b-it-GGUF',
    state: 'stopped',
    quant: 'Q4_K_M',
    sizeGb: 16.5,
    engine: 'llama.cpp',
    gpuGb: 22.1,
    ramGb: 0,
    context: '128K',
    fit: 'good',
  },
  {
    id: 'scout',
    group: 'onPc',
    name: 'Llama 4 Scout 17B-16E',
    secondary: 'unsloth/Llama-4-Scout-17B-16E-Instruct-GGUF',
    state: 'stopped',
    quant: 'Q4_K_M',
    sizeGb: 65.4,
    engine: 'llama.cpp',
    gpuGb: 14,
    ramGb: 56,
    context: '128K',
    fit: 'half',
  },
  {
    id: 'glm',
    group: 'onPc',
    name: 'GLM-5.3 Flash',
    secondary: 'local',
    state: 'stopped',
    quant: 'IQ2_S',
    sizeGb: 100,
    engine: 'Strata',
    gpuGb: 30,
    ramGb: 76,
    context: '262K',
    fit: 'tight',
  },
  {
    id: 'oss',
    group: 'onPc',
    name: 'gpt-oss 120B',
    secondary: 'openai/gpt-oss-120b',
    state: 'failed',
    quant: 'MXFP4',
    sizeGb: 63.4,
    engine: 'vLLM',
    gpuGb: 32,
    ramGb: 36,
    over: true,
    context: '128K',
    fit: 'no',
  },
  {
    id: 'devstral',
    group: 'downloading',
    name: 'Devstral Small 2507',
    secondary: 'unsloth/Devstral-Small-2507-GGUF',
    state: 'dl',
    quant: 'Q5_K_M',
    sizeGb: 16.8,
    engine: 'llama.cpp',
    gpuGb: 18,
    ramGb: 0,
    context: '128K',
    fit: 'good',
    progress: 38,
  },
];

/** The context-length stops of the slider specimens. */
export const CONTEXT_STOPS: readonly string[] = ['4K', '8K', '16K', '32K', '64K', '128K', '200K', '262K'];

/** A German-length set of labels, shown whatever the page language is, to prove that segments grow. */
export const GERMAN_PLACEMENT: readonly { readonly value: string; readonly label: string }[] = [
  { value: 'auto', label: 'Automatisch' },
  { value: 'gpu', label: 'Alles auf GPU' },
  { value: 'split', label: 'Schichten teilen' },
  { value: 'experts', label: 'Experten im RAM' },
];

/** Literals the specimen shows that are neither words nor numbers to format: names, flags, quants. */
export const LITERAL = {
  scout: 'Llama 4 Scout 17B-16E',
  stops: '4K 8K 16K 32K 64K 128K',
  codeLine: 'http://127.0.0.1:8081/v1 \u00b7 --ctx-size 131072',
  quantMedium: 'Q4_K_M',
  size: '21.4 GB',
  flag: '--ctx-size 131072',
  devstral: 'Devstral Small 2507',
  context128: '128K',
} as const;

export const ENGINE = { llama: 'llama.cpp', vllm: 'vLLM', vllmVersion: 'vLLM 0.11', ninfer: 'NInfer' } as const;
