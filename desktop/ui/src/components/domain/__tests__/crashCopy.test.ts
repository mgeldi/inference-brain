import { describe, expect, it } from 'vitest';

import { PSEUDO_GROWTH, mapLeaves, pseudo } from '../../../i18n';
import { crashDe } from '../../../i18n/crashDe';
import { crashEn, type CrashWords } from '../../../i18n/crashEn';

// The crash dialog's words are its own catalog: the dialog is a lazy chunk, and its words must not
// sit in the catalog every screen loads (tools/audit-dist.mjs measures the initial JavaScript). The
// same rules hold as for `en.ts` and `de.ts` (src/i18n/i18n.test.ts): the same keys, the same
// placeholders, no empty value, and German that addresses nobody (docs/development/copy.md rule 3).

/** Every leaf of a catalog as `dotted.path` to its text. */
function leaves(tree: object, prefix = ''): Map<string, string> {
  const found = new Map<string, string>();
  for (const [key, value] of Object.entries(tree) as [string, string | object][]) {
    const path = prefix === '' ? key : `${prefix}.${key}`;
    if (typeof value === 'string') {
      found.set(path, value);
    } else {
      for (const [inner, text] of leaves(value, path)) found.set(inner, text);
    }
  }
  return found;
}

const placeholders = (text: string): string[] => [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1] ?? '').sort();

describe('the crash dialog’s own catalog answers in both languages', () => {
  const english = leaves(crashEn);
  const german = leaves(crashDe);

  it('has the same keys in both languages', () => {
    expect([...german.keys()].sort()).toEqual([...english.keys()].sort());
  });

  it('has the same placeholders in every value', () => {
    const different = [...english].filter(([key, text]) => placeholders(text).join() !== placeholders(german.get(key) ?? '').join());

    expect(different.map(([key]) => key)).toEqual([]);
  });

  it('has no empty value, and names the model in its title', () => {
    expect([...english, ...german].filter(([, text]) => text.trim() === '')).toEqual([]);
    expect(placeholders(english.get('title') ?? '')).toEqual(['model']);
    expect(placeholders(german.get('title') ?? '')).toEqual(['model']);
  });

  it('addresses nobody in German', () => {
    const addressed = [...german].filter(([, text]) => /\b(du|dein|deine|deinem|deiner|dir|sie|ihr|ihre|ihn)\b/i.test(text));

    expect(addressed).toEqual([]);
  });

  it('says the three causes in the words the task gives, in English', () => {
    const causes: CrashWords['cause'] = {
      mtp: 'The settings ask for look-ahead (MTP), but this model file has no MTP head. Choose a preset without it.',
      oom: 'The card ran out of memory. Lower the memory (context) or choose a smaller preset.',
      architecture: 'This llama.cpp build cannot read this model file. A newer build may.',
    };

    expect(crashEn.cause).toEqual(causes);
  });

  it('says the same causes and the folder button in the German the task gives', () => {
    expect(crashDe.cause.mtp).toBe('Die Einstellungen verlangen Vorausschau (MTP), aber diese Modelldatei hat keinen MTP-Kopf. Eine Voreinstellung ohne MTP wählen.');
    expect(crashDe.cause.oom).toBe('Der Grafikkarte ging der Speicher aus. Weniger Gedächtnis (Kontext) oder eine kleinere Voreinstellung wählen.');
    expect(crashDe.cause.architecture).toBe('Dieser llama.cpp-Build kann diese Modelldatei nicht lesen. Ein neuerer Build kann es vielleicht.');
    expect(crashDe.openFolder).toBe('Absturzordner öffnen');
  });

  it('grows every value in the pseudo-locale, with the placeholders intact', () => {
    const expanded = leaves(mapLeaves(crashEn, pseudo));

    for (const [key, text] of english) {
      const long = expanded.get(key) ?? '';
      expect(long.length, key).toBeGreaterThanOrEqual(Math.ceil(text.length * PSEUDO_GROWTH));
      expect(placeholders(long), key).toEqual(placeholders(text));
    }
  });
});
