// The pending changes of the page as phrases for the bar: what changed, and for the memory from
// where. Only what is staged and moves a value is listed (`staging.ts` has dropped the rest).
import type { I18n } from '../../i18n';
import { changeKinds } from './staging';
import type { ChangeWords } from './words';
import { kText } from './words';
import type { ModelDetail } from './useModelDetail';
import { KNOB, valueOf } from './knobs';
import { tokensOf } from './context';
import { bytesText } from '../models/words';

export function changesOf(i18n: I18n, detail: Pick<ModelDetail, 'edits' | 'staged' | 'baseline' | 'identity' | 'vision'>): readonly ChangeWords[] {
  const saved = tokensOf(valueOf(detail.baseline, KNOB.context));
  // One setting is one control of the Expert view: the two sides of the cache type are one.
  const expert = new Set(detail.edits.filter((edit) => edit.field in detail.staged.expert).map((edit) => edit.field.split('.')[0])).size;
  const { identity } = detail;
  return changeKinds(detail.edits, detail.staged, identity).map((kind) => ({
    kind,
    from: kind === 'context' && saved !== null ? kText(i18n, saved) : null,
    to: kind === 'context' && detail.staged.context !== null ? kText(i18n, detail.staged.context) : '',
    preset: detail.staged.preset,
    thinking: detail.staged.thinking,
    vision: detail.staged.vision,
    fetch: detail.vision.fetch === null ? null : bytesText(detail.vision.fetch, i18n),
    count: expert,
    value: kind === 'name' ? identity.nameShown : kind === 'alias' ? (identity.alias ?? '') : undefined,
  }));
}
