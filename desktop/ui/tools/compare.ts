// `pnpm compare <screen> <scenario> <theme>`: the side-by-side image of the visual protocol, the
// mockup shot on the left and the build on the right, written to target/desktop-shots/compare/.
//
//   IB_MOCKUP_SHOTS=<directory of the mockup PNGs>  (read from outside the repository, never copied in)
//   pnpm compare home lease dark [--lang en] [--run <dir of target/desktop-shots>] [--mockup <file stem>]
//
// The build shot is the one a Playwright spec wrote: target/desktop-shots/<run>/<screen>-<scenario>-
// <theme>-<lang>.png; without --run the newest run that has it. Playwright composes the image (no
// image library). Exit status: 0 written, 2 for a usage problem or a missing file.
import { mkdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { chromium } from '@playwright/test';

import { buildFile, mockupFile, newestRunWith, outputFile, pageHtml, parseArgs } from './compare-lib.ts';

const SHOTS = resolve(import.meta.dirname, '../../../target/desktop-shots');

function dataUri(path: string): string {
  return `data:image/png;base64,${readFileSync(path).toString('base64')}`;
}

async function main(argv: readonly string[]): Promise<number> {
  const args = parseArgs(argv);
  if (typeof args === 'string') {
    console.error(args);
    return 2;
  }
  const mockups = process.env.IB_MOCKUP_SHOTS;
  if (mockups === undefined || mockups === '') {
    console.error('IB_MOCKUP_SHOTS names the directory of the mockup PNGs (outside the repository); it is not set.');
    return 2;
  }
  const mockupPath = join(mockups, mockupFile(args));
  const run = args.run ?? newestRunWith(SHOTS, buildFile(args));
  const buildPath = run === null ? null : join(SHOTS, run, buildFile(args));
  try {
    if (buildPath === null) throw new Error(`no run in ${SHOTS} has ${buildFile(args)}; run the screen's spec first`);
    const html = pageHtml(dataUri(mockupPath), dataUri(buildPath));
    const browser = await chromium.launch();
    try {
      const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
      await page.setContent(html);
      mkdirSync(join(SHOTS, 'compare'), { recursive: true });
      const target = join(SHOTS, 'compare', outputFile(args));
      await page.screenshot({ path: target, fullPage: true });
      console.log(`[compare] ${target}\n  mockup ${mockupPath}\n  build  ${buildPath}`);
    } finally {
      await browser.close();
    }
  } catch (error) {
    console.error(`[compare] ${error instanceof Error ? error.message : String(error)}`);
    return 2;
  }
  return 0;
}

process.exitCode = await main(process.argv.slice(2));
