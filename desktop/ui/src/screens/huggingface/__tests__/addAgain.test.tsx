import { renderToStaticMarkup } from 'react-dom/server';
import { MemoryRouter } from 'react-router';
import { describe, expect, it } from 'vitest';

import { I18nProvider } from '../../../i18n/react';
import { AddAgain } from '../DownloadView';

const buttons = (addTo: readonly string[], final: boolean): readonly string[] =>
  [...renderToStaticMarkup(<I18nProvider language="en"><MemoryRouter><AddAgain addTo={addTo} final={final} onAdd={() => undefined} /></MemoryRouter></I18nProvider>).matchAll(/<button[^>]*>(.*?)<\/button>/g)].map((match) => match[1] ?? '');

describe('a verified file its engine did not take', () => {
  it('can go to every installed engine that reads it', () => {
    expect(buttons(['llama-cpp', 'strata'], false)).toEqual(['Add with llama.cpp', 'Add with Strata']);
  });

  it('is not offered to Strata again when the refusal is the file’s own', () => {
    expect(buttons(['llama-cpp', 'strata'], true)).toEqual(['Add with llama.cpp']);
    expect(buttons(['strata'], true)).toEqual([]);
  });

  it('can be tried again with the only engine there is', () => {
    expect(buttons(['strata'], false)).toEqual(['Add it again']);
  });
});
