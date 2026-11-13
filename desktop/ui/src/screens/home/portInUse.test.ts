// WIN-220: a start refused because another program holds the port reads, under the head, as the
// window's own sentence that names the port and the way out, in both languages, never the operating
// system's line; any other refusal keeps the daemon's words.
import { describe, expect, it } from 'vitest';

import { createI18n } from '../../i18n';
import { codeOf, portOf } from '../preflight/startFlow';
import { codedWords } from './useHomeActions';

const RESULT = { error_code: 'port_in_use', port: 8083 };

describe('port in use', () => {
  it('reads the code and the port of a failed job', () => {
    expect(codeOf(RESULT)).toBe('port_in_use');
    expect(portOf(RESULT)).toBe(8083);
    expect(portOf({ error_code: 'port_in_use' })).toBeNull();
    expect(portOf(null)).toBeNull();
  });

  it('says the port and the remedy in English and German', () => {
    const en = codedWords('port_in_use', 8083, createI18n('en').t);
    const de = codedWords('port_in_use', 8083, createI18n('de').t);
    expect(en).toContain('Port 8083 is already used by another program');
    expect(en).toContain('Choose another port');
    expect(de).toContain('Port 8083 ist schon von einem anderen Programm');
    expect(de).toContain('anderen Port');
    for (const words of [en, de]) expect(words).not.toContain('os error');
  });

  it('leaves every other refusal to the daemon\'s words', () => {
    expect(codedWords('member_missing', 8083, createI18n('en').t)).toBeNull();
    expect(codedWords('port_in_use', null, createI18n('en').t)).toBeNull();
    expect(codedWords(null, null, createI18n('en').t)).toBeNull();
  });
});
