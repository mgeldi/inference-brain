import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import type { ReactNode } from 'react';

import type { Language } from '../../../i18n';
import { I18nProvider } from '../../../i18n/react';
import { crashDe } from '../../../i18n/crashDe';
import { crashEn } from '../../../i18n/crashEn';
import { CrashContent, crashTitleOf, crashWordsOf } from '../CrashDialog';

// The dialog a person reaches from "Why?": one plain-language line when the cause is known, the
// lines the backend wrote in a monospace block that scrolls, and the way to the folder they sit in.
// These tests draw the dialog's content as it stands in each of its states — reading, read, refused
// — in all three languages the window speaks, and check the words and the affordances a person (and
// assistive technology) gets, from the markup.

const noop = (): void => undefined;

const MTP_LINES = [
  '0.002.293 I load_backend: loaded CPU, 0 plugins',
  '0.243.050 E ggml_fill_tensor: model does not contain MTP layers (n_layer = 48)',
  '0.243.061 E load_backend: ggml_fill_tensor failed with status 1',
  '0.243.062 I main: exiting',
];

function draw(node: ReactNode, language: Language = 'en'): string {
  return renderToStaticMarkup(<I18nProvider language={language}>{node}</I18nProvider>);
}

/** The content of the dialog once the lines are in: the lines, and whether this shell can open their folder. */
function read(lines: readonly string[] = MTP_LINES, openFolder: (() => void) | null = noop): string {
  return draw(
    <CrashContent reading={false} lines={lines} cause="mtp" refusal={null} openFolder={openFolder} onClose={noop} />,
  );
}

describe('the crash dialog says the cause and shows the lines it read', () => {
  it('says the recognised cause in one plain line, in both languages', () => {
    expect(read()).toContain(crashEn.cause.mtp);
    expect(
      draw(<CrashContent reading={false} lines={MTP_LINES} cause="oom" refusal={null} openFolder={noop} onClose={noop} />),
    ).toContain(crashEn.cause.oom);
    const german = draw(
      <CrashContent reading={false} lines={MTP_LINES} cause="architecture" refusal={null} openFolder={noop} onClose={noop} />,
      'de',
    );
    expect(german).toContain(crashDe.cause.architecture);
  });

  it('says no cause line when the lines name no cause', () => {
    const html = draw(
      <CrashContent reading={false} lines={['0.243.062 I main: exiting']} cause={null} refusal={null} openFolder={noop} onClose={noop} />,
    );

    expect(html).not.toContain(crashEn.cause.mtp);
    expect(html).not.toContain(crashEn.cause.oom);
    expect(html).not.toContain('llama.cpp');
    expect(html).toContain('main: exiting');
  });

  it('shows every raw line in a monospace block that scrolls, and never runs sideways', () => {
    const html = read();

    for (const line of MTP_LINES) expect(html).toContain(line);
    expect(html).toContain('font-mono');
    expect(html).toContain('overflow-y-auto');
    expect(html).toContain('max-h-');
    // No horizontal overflow: the lines wrap, on words first and in the middle where a word is long.
    expect(html).toContain('whitespace-pre-wrap');
    expect(html).toContain('break-words');
    expect(html).toContain('overflow-x-hidden');
    expect(html).toContain(crashEn.lines);
    expect(html).toContain(`aria-label="${crashEn.lines}"`);
  });

  it('is reachable by keyboard: the lines scroll on their own, and the footer has both actions', () => {
    const html = read();

    // The server writes the attributes in lower case, as HTML does.
    expect(html).toContain('tabindex="0"');
    expect(html).toContain(`>Open the crash folder<`);
    expect(html).toContain('>Close<');
    expect(html).toContain('type="button"');
  });

  it('opens the folder in the words the task gives, in German too', () => {
    const german = draw(
      <CrashContent reading={false} lines={MTP_LINES} cause="mtp" refusal={null} openFolder={noop} onClose={noop} />,
      'de',
    );

    expect(german).toContain('>Absturzordner öffnen<');
    expect(german).toContain('>Schließen<');
    expect(german).toContain(crashDe.cause.mtp);
  });

  it('offers the folder only to a shell that can open it', () => {
    expect(read(MTP_LINES, null)).not.toContain(crashEn.openFolder);
    expect(read()).toContain(crashEn.openFolder);
  });
});

describe('the crash dialog is never silent while it reads, and never silent when it cannot read', () => {
  it('says it is reading, in the busy state of the window, and shows the shape of the lines to come', () => {
    const html = draw(
      <CrashContent reading lines={[]} cause={null} refusal={null} openFolder={noop} onClose={noop} />,
    );

    expect(html).toContain(crashEn.reading);
    expect(html).toContain('aria-busy="true"');
    expect(html).not.toContain('ggml_fill_tensor');
    expect(html).toContain('animate-pulse');
    const german = draw(<CrashContent reading lines={[]} cause={null} refusal={null} openFolder={noop} onClose={noop} />, 'de');
    expect(german).toContain(crashDe.reading);
  });

  it('says the refusal in words, its own and the shell’s, when the folder cannot be read', () => {
    const html = draw(
      <CrashContent
        reading={false}
        lines={[]}
        cause={null}
        refusal="That path is not a crash folder of this product."
        openFolder={noop}
        onClose={noop}
      />,
    );

    expect(html).toContain(crashEn.refused);
    expect(html).toContain('That path is not a crash folder of this product.');
    expect(html).toContain('role="alert"');
    expect(html).not.toContain('ggml_fill_tensor');
  });

  it('says a refusal that has no words of its own with its own sentence alone', () => {
    const html = draw(<CrashContent reading={false} lines={[]} cause={null} refusal="" openFolder={noop} onClose={noop} />);

    expect(html).toContain(crashEn.refused);
  });
});

describe('the crash dialog names the model it is about', () => {
  it('names the model in its title, in both languages, and a model it cannot name', () => {
    expect(crashTitleOf(crashWordsOf('en'), 'Aster 35B-A3B')).toBe('The crash of Aster 35B-A3B');
    expect(crashTitleOf(crashWordsOf('de'), 'Aster 35B-A3B')).toBe('Der Absturz von Aster 35B-A3B');
    expect(crashTitleOf(crashWordsOf('en'), null)).toBe('The crash of the model');
    expect(crashTitleOf(crashWordsOf('de'), null)).toBe('Der Absturz des Modells');
  });

  it('is the same words as its own catalog, and longer in the pseudo-locale', () => {
    expect(crashWordsOf('en')).toBe(crashEn);
    expect(crashWordsOf('de')).toBe(crashDe);
    expect(crashWordsOf('xx').cause.oom.length).toBeGreaterThan(crashEn.cause.oom.length);
    expect(crashTitleOf(crashWordsOf('xx'), 'Aster 35B-A3B')).toContain('Aster 35B-A3B');
  });

  it('fills a model name that holds the placeholder of a title, and keeps the title whole', () => {
    expect(crashTitleOf(crashWordsOf('en'), '{model}')).toBe('The crash of {model}');
    expect(crashTitleOf(crashWordsOf('en'), 'Aster 35B-A3B')).not.toMatch(/[{}]/);
  });
});
