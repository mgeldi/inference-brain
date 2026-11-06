// Audits a built front end (dist/) before it is embedded in the desktop app.
//
//   node tools/audit-dist.mjs <dist-dir> [--fixture] [--config <file>]
//
// It fails (exit 1, one line per finding) on:
//   - an http(s):// string that is not on the allow-list of tools/audit-config.json (the app loads
//     nothing from the network; the allow-list holds XML namespaces and one error-text string);
//   - a required font (a .woff2 whose name starts with an entry of "requiredFonts") missing;
//   - a forbidden string (the fixture sentinel) in any text file, unless --fixture is given;
//   - the initial JavaScript (the scripts index.html loads, gzip) or the whole directory over budget.
// It prints the measured sizes either way. Start at `audit`.
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const TEXT_EXTENSIONS = new Set(['.html', '.js', '.mjs', '.css', '.json', '.svg', '.txt', '.map']);
const URL_PATTERN = /https?:\/\/[^\s"'`)<>\\]+/g;

function walk(directory) {
  const files = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) files.push(...walk(path));
    else files.push(path);
  }
  return files.sort();
}

function extension(path) {
  const dot = path.lastIndexOf('.');
  return dot < 0 ? '' : path.slice(dot).toLowerCase();
}

/** The script files index.html loads on start: module scripts and modulepreload links. */
function initialScripts(root, html) {
  const found = new Set();
  const pattern = /<(?:script[^>]*\ssrc|link[^>]*\shref)="([^"]+\.js)"/g;
  for (const match of html.matchAll(pattern)) {
    const reference = match[1];
    if (reference === undefined || /^[a-z]+:/.test(reference)) continue;
    found.add(resolve(root, reference.replace(/^\//, '')));
  }
  return [...found];
}

/** Returns { findings, measured } for the directory `root`; does not print or exit. */
export function audit(root, config, { fixture }) {
  const findings = [];
  const files = walk(root);
  const allowed = config.allowedUrls.map((entry) => entry.prefix);
  // `prefix` is a whole URL, or a path prefix ending in "/": "https://a.example" must not allow
  // "https://a.example.evil.test".
  const isAllowed = (url) =>
    allowed.some(
      (prefix) =>
        url === prefix ||
        (url.startsWith(prefix) && (prefix.endsWith('/') || /^[/?#]/.test(url.slice(prefix.length)))),
    );

  for (const file of files) {
    if (!TEXT_EXTENSIONS.has(extension(file))) continue;
    const text = readFileSync(file, 'utf8');
    const name = relative(root, file);
    for (const url of new Set(text.match(URL_PATTERN) ?? [])) {
      if (!isAllowed(url)) findings.push(`${name}: external URL ${url}`);
    }
    if (!fixture) {
      for (const { text: needle, reason } of config.forbiddenStrings) {
        if (text.includes(needle)) findings.push(`${name}: contains "${needle}" (${reason})`);
      }
    }
  }

  const fonts = files.filter((file) => extension(file) === '.woff2').map((file) => relative(root, file));
  for (const stem of config.requiredFonts) {
    // basename, not a split on '/': on Windows `relative` answers with backslashes.
    if (!fonts.some((font) => basename(font).startsWith(stem))) {
      findings.push(`missing font: no ${stem}*.woff2 in the build`);
    }
  }

  const total = files.reduce((sum, file) => sum + statSync(file).size, 0);
  let indexHtml = '';
  try {
    indexHtml = readFileSync(join(root, 'index.html'), 'utf8');
  } catch {
    findings.push('index.html is missing');
  }
  const initialGzip = initialScripts(root, indexHtml).reduce(
    (sum, file) => sum + gzipSync(readFileSync(file)).length,
    0,
  );
  if (initialGzip > config.budget.initialJsGzipBytes) {
    findings.push(`initial JavaScript is ${initialGzip} bytes gzip, budget ${config.budget.initialJsGzipBytes}`);
  }
  if (total > config.budget.totalBytes) {
    findings.push(`the build is ${total} bytes, budget ${config.budget.totalBytes}`);
  }
  return { findings, measured: { initialGzip, total, files: files.length } };
}

function main(argv) {
  const args = argv.slice(2);
  let fixture = false;
  let configPath = join(dirname(fileURLToPath(import.meta.url)), 'audit-config.json');
  const positional = [];
  for (let index = 0; index < args.length; index += 1) {
    if (args[index] === '--fixture') fixture = true;
    else if (args[index] === '--config') configPath = resolve(args[(index += 1)] ?? '');
    else positional.push(args[index]);
  }
  const [directory] = positional;
  if (directory === undefined || positional.length !== 1) {
    console.error('usage: node tools/audit-dist.mjs <dist-dir> [--fixture] [--config <file>]');
    return 2;
  }
  const config = JSON.parse(readFileSync(configPath, 'utf8'));
  const { findings, measured } = audit(resolve(directory), config, { fixture });
  console.log(
    `[audit] ${measured.files} files, initial JavaScript ${measured.initialGzip} bytes gzip ` +
      `(budget ${config.budget.initialJsGzipBytes}), total ${measured.total} bytes (budget ${config.budget.totalBytes})`,
  );
  for (const finding of findings) console.error(`[audit] FAIL ${finding}`);
  return findings.length === 0 ? 0 : 1;
}

if (process.argv[1] !== undefined && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv);
}
