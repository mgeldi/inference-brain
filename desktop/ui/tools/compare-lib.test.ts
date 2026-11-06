import { mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';

import { buildFile, mockupFile, newestRunWith, outputFile, pageHtml, parseArgs, type CompareArgs } from './compare-lib.ts';

function args(line: string): CompareArgs {
  const parsed = parseArgs(line.split(' '));
  if (typeof parsed === 'string') throw new Error(parsed);
  return parsed;
}

describe('pnpm compare', () => {
  it('names the mockup shot for the default scenario without the scenario', () => {
    expect(mockupFile(args('home ready dark'))).toBe('home-dark.png');
    expect(mockupFile(args('models ready light'))).toBe('models-light.png');
  });

  it('names the mockup shot for another scenario with it', () => {
    expect(mockupFile(args('home lease dark'))).toBe('home-lease-dark.png');
    expect(mockupFile(args('home notel light'))).toBe('home-notel-light.png');
  });

  it('takes the mockup file stem from the command line when the mockup state has another name', () => {
    expect(mockupFile(args('model-detail ready dark --mockup model-detail-expert-raw-dark'))).toBe(
      'model-detail-expert-raw-dark.png',
    );
  });

  it('names the build shot and the output the way the specs and the protocol do', () => {
    const asked = args('home lease dark --lang de');
    expect(buildFile(asked)).toBe('home-lease-dark-de.png');
    expect(outputFile(asked)).toBe('home-lease-dark.png');
    expect(buildFile(args('home ready light'))).toBe('home-ready-light-en.png');
  });

  it('says what is wrong with the arguments', () => {
    expect(parseArgs(['home', 'ready'])).toContain('usage');
    expect(parseArgs(['home', 'ready', 'blue'])).toContain('dark or light');
    expect(parseArgs(['home', 'ready', 'dark', '--lang'])).toContain('needs a value');
    expect(parseArgs(['home', 'ready', 'dark', '--size', '1'])).toContain('unknown option');
    expect(parseArgs(['home', 'ready', 'dark', 'extra'])).toContain('usage');
  });

  it('puts the mockup on the left and the build on the right', () => {
    const html = pageHtml('data:image/png;base64,AAAA', 'data:image/png;base64,BBBB');
    expect(html.indexOf('AAAA')).toBeLessThan(html.indexOf('BBBB'));
    expect(html).toContain('<figcaption>mockup</figcaption>');
    expect(html).toContain('<figcaption>build</figcaption>');
  });
});

describe('the run that holds a build shot', () => {
  let root = '';
  afterEach(() => {
    if (root !== '') rmSync(root, { recursive: true, force: true });
  });

  it('is the newest one that has the file, and never the compare directory', () => {
    root = mkdtempSync(join(tmpdir(), 'ib-compare-'));
    for (const [run, seconds] of [['old', 100], ['new', 200], ['compare', 300]] as const) {
      mkdirSync(join(root, run));
      const file = join(root, run, 'home-ready-dark-en.png');
      writeFileSync(file, 'x');
      utimesSync(file, seconds, seconds);
    }
    mkdirSync(join(root, 'empty'));
    expect(newestRunWith(root, 'home-ready-dark-en.png')).toBe('new');
    expect(newestRunWith(root, 'missing.png')).toBeNull();
    expect(newestRunWith(join(root, 'nowhere'), 'home-ready-dark-en.png')).toBeNull();
  });
});
