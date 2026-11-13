import { describe, expect, it, vi } from 'vitest';

import { createI18n, type MessageKey, type MessageValues } from '../../i18n';
import type { IbApi, Notice } from '../../api';
import { INITIAL_STATE, createStore, toastOf, type ToastEntry } from '../store';
import { missingValues, wordsOfToast } from '../toastWords';

const english = createI18n('en');
const german = createI18n('de');

function entry(fields: Partial<ToastEntry> & Pick<ToastEntry, 'title'>): ToastEntry {
  return { id: 'toast-1', kind: 'bad', ...fields };
}

describe('a toast never shows a placeholder it could not fill', () => {
  it('drops a body whose value is missing: the literal `{words}` of the install refusal', () => {
    const toast = wordsOfToast(
      entry({ title: 'engines.toast.installFailed', description: 'engines.toast.words', values: { engine: 'llama.cpp' } }),
      { engine: 'llama.cpp' },
      english,
    );

    expect(toast?.title).toBe('llama.cpp could not be installed');
    expect(toast?.description).toBeUndefined();
    expect(Object.values(toast ?? {}).join(' ')).not.toMatch(/[{}]/);
  });

  it('drops a body that comes out blank, so no empty line is drawn under the title', () => {
    const toast = wordsOfToast(
      entry({ title: 'engines.toast.installFailed', description: 'engines.toast.words' }),
      { engine: 'vLLM', words: '   ' },
      german,
    );

    expect(toast?.title).toBe('vLLM ließ sich nicht installieren');
    expect(toast?.description).toBeUndefined();
  });

  it('keeps a body that is filled', () => {
    const toast = wordsOfToast(
      entry({ title: 'engines.toast.installFailed', description: 'engines.toast.words' }),
      { engine: 'vLLM', words: 'The disk is full.' },
      english,
    );

    expect(toast?.description).toBe('The disk is full.');
    expect(toast?.kind).toBe('bad');
  });

  it('draws nothing when the title itself cannot be said, rather than a title that may be wrong', () => {
    expect(wordsOfToast(entry({ kind: 'good', title: 'engines.toast.installed' }), { engine: 'vLLM' }, english)).toBeNull();
  });

  it('says a toast of the store in both languages without a brace, for every notice the shell can send', () => {
    const notices: readonly Notice[] = [
      { kind: 'model_stopped_from_outside', model: 'alpha' },
      { kind: 'model_reloaded', model: 'alpha' },
      { kind: 'resume_gave_up', model: 'alpha' },
      { kind: 'daemon_stopped_by_user' },
      { kind: 'download_not_added', job: 'job-1', file: 'model.gguf' },
      { kind: 'prefs_restored', path: '/opt/example/ui.toml' },
      { kind: 'token_regenerated' },
    ];
    for (const notice of notices) {
      const made = toastOf(notice);
      if (made === null) continue;
      for (const i18n of [english, german]) {
        const toast = wordsOfToast({ ...made, id: 'toast-1' }, made.values, i18n);
        expect(toast?.title, notice.kind).not.toMatch(/[{}]/);
        expect(toast?.kind, `${notice.kind} said its title`).toBe(made.kind);
        if (made.description !== undefined) expect(toast?.description, notice.kind).toBeDefined();
        expect(missingValues(made), notice.kind).toEqual([]);
      }
    }
  });
});

describe('a toast given too few values is said where it is raised', () => {
  const api = {} as IbApi;
  const short: ToastEntry = { id: 'x', kind: 'bad', title: 'engines.toast.installFailed', description: 'engines.toast.words', values: { engine: 'vLLM' } };

  it('names the placeholders that no value fills', () => {
    expect(missingValues(short)).toEqual(['engines.toast.words: {words}']);
    expect(missingValues({ ...short, values: { engine: 'vLLM', words: '' } })).toEqual([]);
  });

  it('writes one console line in a development build, and none for a toast that is whole', () => {
    const said = vi.spyOn(console, 'error').mockImplementation(() => undefined);
    const store = createStore(api, INITIAL_STATE);

    store.dispatch({ kind: 'toast', toast: { kind: 'bad', title: 'engines.toast.installFailed', description: 'engines.toast.words', values: { engine: 'vLLM', words: 'x' } } });
    expect(said).not.toHaveBeenCalled();
    store.dispatch({ kind: 'toast', toast: { kind: 'bad', title: 'engines.toast.installFailed', description: 'engines.toast.words', values: { engine: 'vLLM' } } });

    expect(said).toHaveBeenCalledTimes(1);
    expect(String(said.mock.calls[0]?.[0])).toContain('engines.toast.words: {words}');
    said.mockRestore();
  });
});

describe('the placeholders of a message are known to the compiler', () => {
  it('asks for every value of the title and the body together', () => {
    const complete: MessageValues<'engines.toast.installFailed' | 'engines.toast.words'> = { engine: 'a', words: 'b' };
    // @ts-expect-error `words` is the placeholder of the body: leaving it out is what showed `{words}`
    const missing: MessageValues<'engines.toast.installFailed' | 'engines.toast.words'> = { engine: 'a' };

    expect([complete, missing]).toHaveLength(2);
  });

  it('is a union of keys for a body picked at run time', () => {
    const key: MessageKey = 'refusal.catalogForeign';
    expect(english.unfilled(key, {})).toEqual([]);
  });
});

describe('a refusal that changed nothing passes like a good toast (WIN-271)', () => {
  it('keeps the mark that lets the toast leave after the hold', () => {
    const values = { engine: 'PolyStrata' };
    const refused = wordsOfToast(entry({ title: 'engines.toast.installFailed', values, passes: true }), values, german);
    const failed = wordsOfToast(entry({ title: 'engines.toast.installFailed', values }), values, german);

    expect(refused?.passes).toBe(true);
    expect(failed?.passes).toBeUndefined();
  });
});
