import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';

import * as ts from 'typescript';
import { describe, expect, it } from 'vitest';

import { en } from '../src/i18n/index.ts';

// The sweep behind "a toast never shows a raw placeholder": every object literal in the app's source
// that describes a toast (a `kind` of good, warn, bad, neutral or info beside a `title` that is a key
// of the catalog) has to give its `values` every placeholder of its title and of its body. A toast
// built from variables is left to the compiler (`MessageValues` types the helper that builds it).

const ROOT = join(import.meta.dirname, '../src');
const KINDS = new Set(['good', 'warn', 'bad', 'neutral', 'info']);

function sources(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return entry.name === '__tests__' || entry.name === '__specimen' ? [] : sources(path);
    return /\.(ts|tsx)$/.test(entry.name) && !entry.name.includes('.test.') ? [path] : [];
  });
}

function textOf(key: string): string | null {
  let node: unknown = en;
  for (const part of key.split('.')) {
    if (typeof node !== 'object' || node === null) return null;
    node = (node as Record<string, unknown>)[part];
  }
  return typeof node === 'string' ? node : null;
}

/** The string literals an expression can be: one, or the two arms of a condition; `null` when it is data. */
function literals(node: ts.Expression): string[] | null {
  if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) return [node.text];
  if (ts.isConditionalExpression(node)) {
    const whenTrue = literals(node.whenTrue);
    const whenFalse = literals(node.whenFalse);
    return whenTrue === null || whenFalse === null ? null : [...whenTrue, ...whenFalse];
  }
  if (ts.isParenthesizedExpression(node)) return literals(node.expression);
  return null;
}

function property(object: ts.ObjectLiteralExpression, name: string): ts.Expression | undefined {
  for (const member of object.properties) {
    if (ts.isPropertyAssignment(member) && ts.isIdentifier(member.name) && member.name.text === name) return member.initializer;
  }
  return undefined;
}

/** The names a `values` literal gives; `null` when it spreads or is not a literal. */
function givenNames(values: ts.Expression | undefined): Set<string> | null {
  if (values === undefined) return new Set();
  if (!ts.isObjectLiteralExpression(values)) return null;
  const names = new Set<string>();
  for (const member of values.properties) {
    if (ts.isShorthandPropertyAssignment(member)) names.add(member.name.text);
    else if (ts.isPropertyAssignment(member) && (ts.isIdentifier(member.name) || ts.isStringLiteral(member.name))) names.add(member.name.text);
    else return null;
  }
  return names;
}

const needs = (text: string): string[] => [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1] ?? '');

interface Site {
  readonly where: string;
  readonly missing: readonly string[];
  readonly checked: boolean;
}

function sweep(): Site[] {
  const found: Site[] = [];
  for (const file of sources(ROOT)) {
    const source = ts.createSourceFile(file, readFileSync(file, 'utf8'), ts.ScriptTarget.ES2022, true, file.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
    const visit = (node: ts.Node): void => {
      if (ts.isObjectLiteralExpression(node)) {
        const kind = property(node, 'kind');
        const title = property(node, 'title');
        const kinds = kind === undefined ? null : literals(kind);
        const keys = title === undefined ? null : literals(title);
        if (kinds?.every((word) => KINDS.has(word)) === true && keys?.every((key) => textOf(key) !== null) === true) {
          const body = property(node, 'description');
          const bodies = body === undefined ? [] : literals(body);
          const given = givenNames(property(node, 'values'));
          const where = `${relative(ROOT, file)}:${String(source.getLineAndCharacterOfPosition(node.getStart()).line + 1)}`;
          if (bodies === null || given === null) {
            found.push({ where, missing: [], checked: false });
          } else {
            const wanted = [...keys, ...bodies].flatMap((key) => needs(textOf(key) ?? ''));
            found.push({ where, missing: [...new Set(wanted)].filter((name) => !given.has(name)), checked: true });
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(source);
  }
  return found;
}

describe('every_toast_of_the_app_fills_the_placeholders_of_its_words', () => {
  const sites = sweep();

  it('finds the toasts of the app, so that a clean sweep means something', () => {
    expect(sites.filter((site) => site.checked).length).toBeGreaterThanOrEqual(10);
  });

  it('leaves no placeholder of a title or a body without a value', () => {
    expect(sites.filter((site) => site.missing.length > 0).map((site) => `${site.where}: ${site.missing.join(', ')}`)).toEqual([]);
  });
});
