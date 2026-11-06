import { describe, expect, it } from 'vitest';

import { createI18n } from './index';

const { said, unfilled, dynamic } = createI18n('en');

describe('said_and_unfilled_know_what_a_message_still_needs', () => {
  it('names the placeholders the values do not fill, once each', () => {
    expect(unfilled('engines.toast.installFailed', {})).toEqual(['engine']);
    expect(unfilled('engines.toast.installFailed', { engine: 'vLLM' })).toEqual([]);
    expect(unfilled('engines.toast.words', { words: '' })).toEqual([]);
    expect(unfilled('refusal.catalogFile')).toEqual([]);
  });

  it('says a message that is filled and nothing for one that is not', () => {
    expect(said('engines.toast.installFailed', { engine: 'vLLM' })).toBe('vLLM could not be installed');
    expect(said('engines.toast.installFailed', {})).toBeNull();
    expect(said('engines.toast.installFailed', { other: 'x' })).toBeNull();
  });

  it('says nothing for words that come out blank, and for a key the catalog does not have', () => {
    expect(said('engines.toast.words', { words: '' })).toBeNull();
    expect(said('engines.toast.words', { words: '  \n' })).toBeNull();
    expect(said('nope.nothing' as never)).toBeNull();
  });

  it('treats a number as a value, zero included', () => {
    expect(said('notice.modelReloaded', {})).toBeNull();
    expect(unfilled('notice.modelReloaded', { model: 0 })).toEqual([]);
    expect(said('notice.modelReloaded', { model: 0 })).toBe('0 is loaded again');
  });

  it('leaves `dynamic` as it was: it still prints a missing placeholder, which is why toasts use `said`', () => {
    expect(dynamic('engines.toast.installFailed', {})).toBe('{engine} could not be installed');
  });
});
