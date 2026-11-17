import { describe, expect, it } from 'vitest';

import { createI18n } from '../i18n';
import { contextText } from '../screens/models/words';
import { tokensShort } from '../screens/home/homeData';
import { tokenSize } from './tokens';

// A memory counts in 1024s, and from a million tokens up it is said in M: 1,048,576 read "1,024K" in
// three places, which is what the long contexts (512K, 1M) would have made of every page.

const en = createI18n('en');
const de = createI18n('de');

describe('a count of tokens as people say it', () => {
  it('says whole K below a million: 4K, 200K, 256K, 512K, and 768K', () => {
    expect([4096, 204_800, 262_144, 524_288, 786_432].map((tokens) => tokenSize(en.format, tokens))).toEqual(['4K', '200K', '256K', '512K', '768K']);
  });

  it('says a million as 1M, and the figures between with at most two decimals', () => {
    expect(tokenSize(en.format, 1_048_576)).toBe('1M');
    expect(tokenSize(en.format, 1_310_720)).toBe('1.25M');
    expect(tokenSize(en.format, 1_572_864)).toBe('1.5M');
    expect(tokenSize(en.format, 2_097_152)).toBe('2M');
  });

  it('writes the decimal comma of German, and the same symbols', () => {
    expect(tokenSize(de.format, 1_310_720)).toBe('1,25M');
    expect(tokenSize(de.format, 1_572_864)).toBe('1,5M');
    expect(tokenSize(de.format, 1_048_576)).toBe('1M');
    expect(tokenSize(de.format, 262_144)).toBe('256K');
  });

  it('never says 1,024K: a count that rounds to it is a million', () => {
    expect(tokenSize(en.format, 1_048_500)).toBe('1M');
    expect(tokenSize(en.format, 1_048_000)).toBe('1,023K');
  });

  it('is what the Models list and Home say of a memory of a million', () => {
    expect(contextText(1_048_576, en)).toBe('1M');
    expect(contextText(1_048_576, de)).toBe('1M');
    expect(contextText(262_144, en)).toBe('256K');
    expect(contextText(0, en)).toBe('');
    expect(tokensShort(1_048_576, en.format, en.t('unit.thousand'), en.t('unit.million'))).toBe('1M');
    expect(tokensShort(262_144, en.format, 'K')).toBe('256K');
    expect(tokensShort(18_432, en.format, 'K')).toBe('18K');
  });
});
