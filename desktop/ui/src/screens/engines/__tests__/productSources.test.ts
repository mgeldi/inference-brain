import { describe, expect, it } from 'vitest';

import { createI18n, de, en } from '../../../i18n';
import faultsRust from '../../../../../../src/product/archive/install_fault.rs?raw';
import notesRust from '../../../../../../src/product/recipes/notes.rs?raw';
import { noteWords } from '../words';

// The words of an install failure and the sentences the product writes about an engine are Rust
// constants (src/product/archive/install_fault.rs, src/product/recipes/notes.rs). The window words
// them from its catalogs, so a code or a sentence added on the Rust side without words here is a
// failure of this test, not a raw English line on a German screen.

describe('what the product says about an install', () => {
  it('has words, in both languages, for every cause it can name, and none names a path or an exit status', () => {
    const codes = [...faultsRust.matchAll(/=> "([a-z_0-9]+)",/g)].map((match) => match[1] ?? '');
    expect(codes).toContain('package_not_found');
    expect(codes.length).toBeGreaterThanOrEqual(9);
    // The causes that the recipes name (`ArchiveError::fault_code`, `RecipeError::fault_code`): the Python checks, and the refusals of Strata's recipe.
    const recipeCodes = ['python_unsupported', 'python_not_found', 'python_missing', 'strata_no_card', 'strata_driver_old', 'strata_card_old', 'strata_figures_unknown'];
    for (const code of [...codes, ...recipeCodes]) {
      for (const catalog of [en, de]) {
        const words = (catalog.engines.fault as Record<string, string>)[code];
        expect(words, `${code} has words`).toBeTypeOf('string');
        expect(words).not.toMatch(/[/\\]|exit status|\.log\b/);
      }
    }
  });

  it('writes every sentence about an engine in a form the window words in German, and English comes back as written', () => {
    const english = createI18n('en');
    const german = createI18n('de');
    const sentences = [...notesRust.matchAll(/const [A-Z0-9_]+: &str =\s*"((?:[^"\\]|\\.)*)";/g)].map((match) => match[1] ?? '');
    expect(sentences.length).toBeGreaterThanOrEqual(23);
    for (const sentence of sentences) {
      expect(noteWords(english, sentence), sentence).toBe(sentence);
      expect(noteWords(german, sentence), sentence).not.toBe(sentence);
    }
  });
});
