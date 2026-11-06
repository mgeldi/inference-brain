import { describe, expect, it } from 'vitest';

import { createI18n } from '../i18n';
import { downloadLine, isLongDownload, REFERENCE_MBIT, secondsAt } from './download';

/** The formatters join a number and its unit with a no-break space; the expectations are written with a plain one. */
const plain = (text: string): string => text.replaceAll('\u00a0', ' ');

describe('how long a download takes at the reference line rate', () => {
  it('uses the line the recommended pairs use', () => {
    expect(REFERENCE_MBIT).toBe(100);
  });

  it('rounds the seconds up, as the library does', () => {
    // 100 Mbit/s is 12.5 MB a second.
    expect(secondsAt(12_500_000)).toBe(1);
    expect(secondsAt(12_500_001)).toBe(2);
    expect(secondsAt(746_647_362)).toBe(60);
    expect(secondsAt(0)).toBe(0);
  });

  it('words the size and the time of both Strata engines, in both languages', () => {
    const english = createI18n('en');
    const german = createI18n('de');
    expect(plain(downloadLine(english, 746_647_362, '712.0 MB'))).toBe('712.0 MB · about 1 min at 100 Mbit/s');
    expect(plain(downloadLine(english, 1_034_654_404, '986.7 MB'))).toBe('986.7 MB · about 2 min at 100 Mbit/s');
    expect(plain(downloadLine(german, 1_034_654_404, '986,7 MB'))).toContain('2 Min.');
    expect(plain(downloadLine(german, 1_034_654_404, '986,7 MB'))).toContain('100 Mbit/s');
  });

  it('calls a download long from half a minute on, so that a small engine says nothing about starting over', () => {
    expect(isLongDownload(163_957_335)).toBe(false);
    expect(isLongDownload(31_457_280)).toBe(false);
    expect(isLongDownload(746_647_362)).toBe(true);
    expect(isLongDownload(1_034_654_404)).toBe(true);
  });
});
