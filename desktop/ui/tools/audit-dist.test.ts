import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';

const script = fileURLToPath(new URL('./audit-dist.mjs', import.meta.url));
const directories: string[] = [];

afterEach(() => {
  for (const directory of directories.splice(0)) rmSync(directory, { recursive: true, force: true });
});

interface Build {
  readonly script?: string;
  readonly css?: string;
  readonly fonts?: readonly string[];
}

/** A dist/ holding an index.html that loads one script, a stylesheet and the given fonts. */
function build({ script: code = 'console.log(1);', css = 'body{margin:0}', fonts = ['InterVariable-ab12.woff2', 'GeistMono-Variable-cd34.woff2'] }: Build = {}) {
  const directory = mkdtempSync(join(tmpdir(), 'ib-audit-'));
  directories.push(directory);
  mkdirSync(join(directory, 'assets'));
  writeFileSync(
    join(directory, 'index.html'),
    '<!doctype html><script type="module" crossorigin src="/assets/index-1.js"></script>' +
      '<link rel="stylesheet" crossorigin href="/assets/index-1.css">',
  );
  writeFileSync(join(directory, 'assets', 'index-1.js'), code);
  writeFileSync(join(directory, 'assets', 'index-1.css'), css);
  for (const font of fonts) writeFileSync(join(directory, 'assets', font), 'wOF2');
  return directory;
}

function run(directory: string, ...extra: string[]) {
  const result = spawnSync(process.execPath, [script, directory, ...extra], { encoding: 'utf8' });
  return { status: result.status, out: result.stdout, err: result.stderr };
}

function withConfig(budget: { initialJsGzipBytes: number; totalBytes: number }) {
  const directory = mkdtempSync(join(tmpdir(), 'ib-audit-config-'));
  directories.push(directory);
  const path = join(directory, 'config.json');
  writeFileSync(
    path,
    JSON.stringify({
      budget,
      requiredFonts: ['InterVariable', 'GeistMono-Variable'],
      allowedUrls: [{ prefix: 'http://www.w3.org/2000/svg', reason: 'namespace' }],
      forbiddenStrings: [{ text: 'sentinel-x', reason: 'fixture' }],
    }),
  );
  return path;
}

describe('the dist audit', () => {
  it('passes a clean build and reports the sizes', () => {
    const result = run(build());

    expect(result.status).toBe(0);
    expect(result.out).toContain('initial JavaScript');
    expect(result.err).toBe('');
  });

  it('allows an XML namespace but fails on any other http(s) URL', () => {
    expect(run(build({ script: 'x("http://www.w3.org/2000/svg")' })).status).toBe(0);

    const lookalike = run(build({ script: 'x("http://www.w3.org/2000/svg.evil.test/a")' }));
    expect(lookalike.status).toBe(1);

    const result = run(build({ css: '@import url(https://fonts.example.com/css);' }));
    expect(result.status).toBe(1);
    expect(result.err).toContain('external URL https://fonts.example.com/css');
  });

  it('fails when a required font is missing', () => {
    const result = run(build({ fonts: ['InterVariable-ab12.woff2'] }));

    expect(result.status).toBe(1);
    expect(result.err).toContain('missing font: no GeistMono-Variable*.woff2');
  });

  it('refuses the fixture sentinel in a production build but not in the fixture build', () => {
    const config = withConfig({ initialJsGzipBytes: 1e6, totalBytes: 1e6 });
    const directory = build({ script: 'const s = "sentinel-x";' });

    const production = run(directory, '--config', config);
    expect(production.status).toBe(1);
    expect(production.err).toContain('contains "sentinel-x"');
    expect(run(directory, '--config', config, '--fixture').status).toBe(0);
  });

  it('fails over the size budgets', () => {
    const directory = build({ script: 'a'.repeat(5000) });

    const small = run(directory, '--config', withConfig({ initialJsGzipBytes: 10, totalBytes: 1e6 }));
    expect(small.status).toBe(1);
    expect(small.err).toContain('initial JavaScript is');

    const total = run(directory, '--config', withConfig({ initialJsGzipBytes: 1e6, totalBytes: 100 }));
    expect(total.status).toBe(1);
    expect(total.err).toContain('the build is');
  });

  it('is a usage error without a directory', () => {
    const result = spawnSync(process.execPath, [script], { encoding: 'utf8' });

    expect(result.status).toBe(2);
    expect(result.stderr).toContain('usage:');
  });
});
