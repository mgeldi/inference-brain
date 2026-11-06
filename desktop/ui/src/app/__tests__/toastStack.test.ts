import { describe, expect, it } from 'vitest';

import { INITIAL_STATE, MAX_KEPT_TOASTS, reduce, type Action, type AppState, type ToastEntry } from '../store';

const REFUSED_TOAST: Omit<ToastEntry, 'id'> = {
  kind: 'bad',
  title: 'engines.toast.installFailed',
  description: 'engines.toast.words',
  values: { engine: 'llama.cpp', words: 'refused' },
};
const REFUSED: Action = { kind: 'toast', toast: REFUSED_TOAST };

function after(...actions: readonly Action[]): AppState {
  return actions.reduce<AppState>(reduce, INITIAL_STATE);
}

describe('an identical toast replaces the one that is shown', () => {
  it('keeps one toast for two presses that were refused in the same words', () => {
    const state = after(REFUSED, REFUSED);

    expect(state.toasts).toHaveLength(1);
    expect(state.toasts[0]?.id).toBe('toast-2');
    expect(state.toastCount).toBe(2);
  });

  it('puts the replacement on top, above the toasts that came between', () => {
    const between: Action = { kind: 'toast', toast: { kind: 'good', title: 'models.added', values: { model: 'alpha' } } };

    const state = after(REFUSED, between, REFUSED);

    expect(state.toasts.map((toast) => toast.title)).toEqual(['engines.toast.installFailed', 'models.added']);
  });

  it('stacks toasts that differ in kind, title, body or any value', () => {
    const other = (change: Partial<Extract<Action, { kind: 'toast' }>['toast']>): Action => ({
      kind: 'toast',
      toast: { ...REFUSED_TOAST, ...change },
    });

    const state = after(
      REFUSED,
      other({ kind: 'warn' }),
      other({ title: 'engines.toast.failed' }),
      other({ description: 'refusal.catalogFile' }),
      other({ values: { engine: 'vLLM', words: 'refused' } }),
      other({ values: { engine: 'llama.cpp', words: 'refused', extra: 1 } }),
    );

    expect(state.toasts).toHaveLength(6);
  });

  it('does not let a value that is only named by one of the two make them the same', () => {
    const a: Action = { kind: 'toast', toast: { kind: 'bad', title: 'engines.toast.failed', values: { x: 1 } } };
    const b: Action = { kind: 'toast', toast: { kind: 'bad', title: 'engines.toast.failed', values: { y: 1 } } };

    expect(after(a, b).toasts).toHaveLength(2);
  });

  it('treats a toast with no values like one with none', () => {
    const bare: Action = { kind: 'toast', toast: { kind: 'neutral', title: 'roles.row.nameCopied' } };
    const empty: Action = { kind: 'toast', toast: { kind: 'neutral', title: 'roles.row.nameCopied', values: {} } };

    expect(after(bare, empty).toasts).toHaveLength(1);
  });

  it('still keeps a bounded few', () => {
    const many = Array.from({ length: MAX_KEPT_TOASTS + 3 }, (_, index): Action => ({
      kind: 'toast',
      toast: { kind: 'good', title: 'models.added', values: { model: `m${String(index)}` } },
    }));

    expect(after(...many, ...many).toasts).toHaveLength(MAX_KEPT_TOASTS);
  });
});
