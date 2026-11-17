// A count of tokens as people say it: `256K` for 262,144, `1M` for 1,048,576. Contexts count in
// 1024s, the way the engines count them. One function for the model page, the Models list and Home,
// so that a memory of a million tokens never reads "1,024K" in one place and "1M" in another. Pure.
import type { Format } from '../i18n/format';

/** The suffix of a size in thousands of tokens: a unit symbol, the same in every language. */
export const K_SUFFIX = 'K';

/** The suffix of a size in millions of tokens (1,048,576 and up). */
export const M_SUFFIX = 'M';

/** Tokens in a "K": the memory sizes are counted the way the engines count them, in 1024s. */
export const TOKENS_PER_K = 1024;

/** Tokens in an "M": 1024 K, 1,048,576. */
export const TOKENS_PER_M = TOKENS_PER_K * TOKENS_PER_K;

/** The two suffixes a size is written with. */
export interface TokenSuffixes {
  readonly thousand: string;
  readonly million: string;
}

const SYMBOLS: TokenSuffixes = { thousand: K_SUFFIX, million: M_SUFFIX };

/** `1.50` as `1.5` and `2.00` as `2`: the trailing zeros of a fraction (either decimal sign) leave. */
function trimmed(figure: string): string {
  return figure.replace(/([.,]\d*?)0+$/, '$1').replace(/[.,]$/, '');
}

/**
 * `tokens` as a size: from a million up the figure is in M with at most two decimals (`1M`, `1.25M`,
 * `2M`), below it in whole K (`512K`, `200K`). The figure follows the language's number format.
 */
export function tokenSize(format: Pick<Format, 'number'>, tokens: number, suffixes: TokenSuffixes = SYMBOLS): string {
  const thousands = Math.round(tokens / TOKENS_PER_K);
  // 1,048,000 tokens is 1,023.4K and rounds to 1,023K; 1,048,500 would round to "1,024K": that is a million.
  if (thousands >= TOKENS_PER_K) return `${trimmed(format.number(tokens / TOKENS_PER_M, 2))}${suffixes.million}`;
  return `${format.number(thousands)}${suffixes.thousand}`;
}
