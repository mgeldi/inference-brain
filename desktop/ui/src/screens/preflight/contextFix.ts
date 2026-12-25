// "Start with less memory" after an engine refused a start for want of room: saves the memory for the
// model and starts it. Loaded when it is pressed (`app/CrashLayer.tsx`).
import type { IbApi } from '../../api';
import type { AppStore } from '../../app/store';
import { DEFAULT_PRESET, failureOf, runAction, runStart, wordsOf } from './startFlow';
import { contextEdit } from './ways';

/** `null` when the model starts, else the words of why not (empty when there are none). */
export async function startWithContext(api: IbApi, store: AppStore, model: string, tokens: number): Promise<string | null> {
  const { product, dashboard } = store.getState();
  const row = dashboard?.models.models.find((candidate) => candidate.key === model) ?? null;
  try {
    const edit = await contextEdit(api, { modelKey: model, product, row }, tokens);
    if (edit === null) return '';
    const failure = failureOf(await runAction(api, store, { action: 'edit_model', key: model, fields: edit.fields }));
    if (failure !== null) return failure;
  } catch (failure) {
    return wordsOf(failure);
  }
  const end = await runStart(api, store, { model, preset: DEFAULT_PRESET, port: null, kind: 'start' });
  if (end.kind === 'blocked') return end.block.words;
  return end.kind === 'refused' ? end.words : null;
}
