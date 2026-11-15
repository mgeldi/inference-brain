import { describe, expect, it } from 'vitest';

import { IbError } from '../../../api';
import { createI18n } from '../../../i18n';
import { wordsOfPreviewFailure } from '../usePreview';

// The product's own refusals of a raw argument were English inside the German page. They
// come with the shell's word and the argument, and the page says them in its language; an engine's
// words (or any refusal without the word) are passed on as they came.
describe('the words of a refused preview', () => {
  const de = createI18n('de');

  it('says a refusal of the product in the page’s language, naming the argument', () => {
    const unknown = new IbError('refused', 'the raw argument `--gibts-nicht` was refused: …', 'raw_unknown_option', { option: '--gibts-nicht', value: null });
    expect(wordsOfPreviewFailure(unknown, de)).toBe('`--gibts-nicht` kennt die installierte Engine nicht und würde damit nicht starten. Schreibweise prüfen oder entfernen.');
    const listen = new IbError('refused', 'the raw argument `--port` is refused: …', 'raw_listen', { option: '--port', value: null });
    expect(wordsOfPreviewFailure(listen, de)).toMatch(/^`--port` geht nicht: Inference Brain legt den Port fest/);
    const value = new IbError('refused', 'model swift: invalid Strata option `--kv` value `f16`', 'raw_invalid_value', { option: '--kv', value: 'f16' });
    expect(wordsOfPreviewFailure(value, de)).toBe('`--kv` nimmt den Wert `f16` nicht an.');
    // An option the supervised adapter does not pass read half English.
    const unsupported = new IbError('refused', 'model swift: model option `--gibts-nicht` is not supported by supervised Strata', 'raw_unsupported_option', {
      option: '--gibts-nicht',
      value: null,
    });
    expect(wordsOfPreviewFailure(unsupported, de)).toBe('`--gibts-nicht` geht nicht: Inference Brain gibt diese Option an die Engine nicht weiter. Aus den Rohargumenten entfernen.');
    // An option llama.cpp removed names what replaces it.
    const removed = new IbError('refused', 'model gale: model option `--no-mmap` was removed from llama.cpp: use `--load-mode none` instead', 'raw_removed_option', {
      option: '--no-mmap',
      value: '--load-mode none',
    });
    expect(wordsOfPreviewFailure(removed, de)).toBe('`--no-mmap` gibt es in der Engine nicht mehr, sie würde damit nicht starten. Stattdessen `--load-mode none` verwenden.');
    expect(wordsOfPreviewFailure(removed, createI18n('en'))).toBe('The engine no longer has `--no-mmap` and would not start with it. Use `--load-mode none` instead.');
    // A vLLM tool-call parser the model's tokenizer cannot serve names the token it needs.
    const parser = new IbError('refused', 'model tiny: model option `--tool-call-parser mistral` needs the token `[TOOL_CALLS]`, …', 'raw_tool_parser_token', {
      option: '--tool-call-parser mistral',
      value: '[TOOL_CALLS]',
    });
    expect(wordsOfPreviewFailure(parser, de)).toBe(
      'Mit `--tool-call-parser mistral` würde vLLM nicht starten: Der Parser braucht das Token `[TOOL_CALLS]`, das der Tokenizer dieses Modells nicht hat. Die Option entfernen oder einen Parser angeben, der zu diesem Modell passt.',
    );
    expect(wordsOfPreviewFailure(parser, createI18n('en'))).toBe(
      'vLLM would not start with `--tool-call-parser mistral`: the parser needs the token `[TOOL_CALLS]`, which this model’s tokenizer does not have. Remove the option, or name a parser that suits this model.',
    );
  });

  it('passes an engine’s words and any other refusal on as they came', () => {
    const engine = new IbError('refused', 'model swift: pack is a native (IQ) pack: it needs --native SHARD1', 'daemon');
    expect(wordsOfPreviewFailure(engine, de)).toBe('model swift: pack is a native (IQ) pack: it needs --native SHARD1');
    expect(wordsOfPreviewFailure(new Error(' plain '), de)).toBe('plain');
    expect(wordsOfPreviewFailure('nothing', de)).toBe('');
  });
});
