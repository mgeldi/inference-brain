// A start the engine refused because the model's memory (context) has no room on the card: its own
// sentence carries the figures (Basalt: "--max-context 1048576 needs 11725 MiB, 10774 MiB
// available"), and this reads them. A sentence in other words reads as nothing, and the window says
// what it says of any stop. Pure.

import type { I18n } from '../i18n';
import { gbFromMib } from './size';
import { tokenSize } from './tokens';

/** What the engine counted, both figures beside the weights that are already on the card. */
export interface ContextShort {
  readonly tokens: number;
  readonly needMib: number;
  readonly freeMib: number;
}

const FIGURES = /--max-context (\d+) needs (\d+) MiB, (\d+) MiB available/;

export function contextShortIn(line: string): ContextShort | null {
  const found = FIGURES.exec(line);
  if (found === null) return null;
  const [tokens, needMib, freeMib] = found.slice(1).map(Number) as [number, number, number];
  return tokens > 0 && needMib > freeMib ? { tokens, needMib, freeMib } : null;
}

/** The refusal of the model that stayed stopped, as the status tells it, or `null` for any other stop. */
export function contextShortOf(status: {
  readonly recovery?: { readonly failed_model?: string | null } | null;
  readonly startup?: { readonly last_error?: string | null } | null;
}): (ContextShort & { readonly model: string }) | null {
  const model = status.recovery?.failed_model ?? '';
  const short = contextShortIn(status.startup?.last_error ?? '');
  return model === '' || short === null ? null : { ...short, model };
}

/** The refusal in the window's words, or `null` for any other stop. */
export function contextShortWords(i18n: I18n, status: Parameters<typeof contextShortOf>[0]): string | null {
  const short = contextShortOf(status);
  if (short === null) return null;
  return i18n.t('notice.contextTooLargeBody', {
    context: tokenSize(i18n.format, short.tokens),
    need: gbFromMib(i18n, short.needMib),
    short: i18n.format.number(short.needMib - short.freeMib),
  });
}

/** Left free: what the other programs hold on the card moves by hundreds of MiB within minutes. */
const SPARE_MIB = 512;
/** The part of the free memory taken to be fixed (buffers that do not shrink with the memory). The engine
 * does not say it; measured on Basalt 0.11 it was under half, and a larger one here only offers less. */
const FIXED_SHARE = 0.6;
const STEP = 8192;

/**
 * A memory that should fit in what was free, in tokens, or `null` when none worth a start does. It is
 * an estimate: the engine measures again when it starts, and a refusal then brings new figures.
 */
export function contextThatFits({ tokens, needMib, freeMib }: ContextShort): number | null {
  const room = freeMib - SPARE_MIB;
  const fixed = room * FIXED_SHARE;
  const fits = Math.floor((tokens * (room - fixed)) / (needMib - fixed) / STEP) * STEP;
  return fits >= STEP ? fits : null;
}
