// Model IDs from the publishers' model cards. Parser names are registered in vLLM 0.34.
import type { MessageKey } from '../../i18n';

interface Release {
  readonly label: string;
  readonly value: string;
  readonly reasoning: string;
  readonly tools: string;
  readonly args?: readonly string[];
  readonly requirements?: MessageKey;
}

export const VLLM_RELEASES: readonly Release[] = [
  { label: 'LFM3 1.7B', value: 'LiquidAI/LFM3-1.7B', reasoning: 'qwen3', tools: 'qwen3_coder' },
  { label: 'ZAYA1 8B', value: 'Zyphra/ZAYA1-8B', reasoning: 'qwen3', tools: 'zaya_xml', args: ['--mamba-cache-dtype', 'float32', '--dtype', 'bfloat16'] },
  { label: 'Ripple 65B Preview', value: 'ricursiveAI/Ripple-65B-Preview', reasoning: 'ripple', tools: 'ripple', requirements: 'models.addSheet.vllmRipple' },
  { label: 'MiniMax M3.1 Flash', value: 'MiniMaxAI/MiniMax-M3.1-Flash', reasoning: 'minimax_m3', tools: 'minimax_m3', args: ['--block-size', '128'], requirements: 'models.addSheet.vllmMiniMax' },
  { label: 'Mistral Large 4 1T-A52B', value: 'mistralai/Mistral-Large-4-1T-A52B', reasoning: 'mistral', tools: 'mistral', requirements: 'models.addSheet.vllmMistral' },
];

/** Model-specific serving options. Parallel placement depends on the machine. */
export function releaseArgs(id: string): string[] {
  const release = VLLM_RELEASES.find((entry) => entry.value === id);
  return release === undefined ? [] : [
    ...(release.args ?? []), '--reasoning-parser', release.reasoning,
    '--enable-auto-tool-choice', '--tool-call-parser', release.tools,
  ];
}

/** Accept an owner and repository name, excluding local paths, URLs, and revisions. */
export function isModelId(value: string): boolean {
  return !value.includes('..') && !value.includes('--') && /^[\w](?:[\w.-]{0,94}[\w])?\/[\w](?:[\w.-]{0,94}[\w])?$/.test(value);
}

/** An adopted runtime can have an unknown version. */
export function supportsVllmReleases(version: string): boolean {
  const parts = /^v?(\d+)\.(\d+)\.(\d+)(?:[+-].*)?$/.exec(version);
  return parts !== null && (Number(parts[1]) > 0 || Number(parts[2]) >= 34);
}
