import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';

// components_contain_no_literal_strings. The ESLint rules (`react/jsx-no-literals` and the
// readable-prop selectors in eslint.config.js) are the gate; this reads the same syntax from the
// TypeScript AST, so that the promise is also pinned where ESLint is not run. DESIGN.md "Copy
// Layer": every label, state name, helper, error, tooltip and unit comes from the catalogs.

const SRC = fileURLToPath(new URL('../src/', import.meta.url));
const ROOTS = ['app', 'components', 'screens'];

/** Props whose value a person reads or hears. */
const READABLE = new Set([
  'aria-label',
  'aria-description',
  'aria-placeholder',
  'aria-roledescription',
  'aria-valuetext',
  'title',
  'alt',
  'placeholder',
]);

function sourceFiles(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    if (entry.isDirectory()) return sourceFiles(path);
    return entry.name.endsWith('.tsx') && !entry.name.endsWith('.test.tsx') ? [path] : [];
  });
}

/** True when `node` is, or can evaluate to, a string literal. */
function yieldsLiteral(node: ts.Expression): boolean {
  // `{' '}` is JSX's own way to keep a space; a string with no visible character is not copy.
  if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) return node.text.trim() !== '';
  if (ts.isTemplateExpression(node)) return true;
  if (ts.isParenthesizedExpression(node)) return yieldsLiteral(node.expression);
  if (ts.isConditionalExpression(node)) return yieldsLiteral(node.whenTrue) || yieldsLiteral(node.whenFalse);
  if (ts.isBinaryExpression(node)) return yieldsLiteral(node.left) || yieldsLiteral(node.right);
  return false;
}

function findings(path: string): string[] {
  const source = ts.createSourceFile(path, readFileSync(path, 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const found: string[] = [];
  const report = (node: ts.Node, what: string) => {
    const { line } = source.getLineAndCharacterOfPosition(node.getStart());
    found.push(`${relative(SRC, path)}:${String(line + 1)} ${what}`);
  };
  const visit = (node: ts.Node): void => {
    if (ts.isJsxText(node) && node.text.trim() !== '') report(node, `text "${node.text.trim().slice(0, 30)}"`);
    if (ts.isJsxExpression(node) && node.expression !== undefined && !ts.isJsxAttribute(node.parent) && yieldsLiteral(node.expression)) {
      report(node, 'string expression as a child');
    }
    if (ts.isJsxAttribute(node) && READABLE.has(node.name.getText())) {
      const value = node.initializer;
      if (value !== undefined && (ts.isStringLiteral(value) || (ts.isJsxExpression(value) && value.expression !== undefined && yieldsLiteral(value.expression)))) {
        report(node, `literal in ${node.name.getText()}`);
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
}

describe('components_contain_no_literal_strings', () => {
  const files = ROOTS.flatMap((root) => sourceFiles(join(SRC, root)));

  it('finds the components to read', () => {
    expect(files.length).toBeGreaterThan(30);
  });

  it('has no text, string child or readable-prop literal in any component or in the specimen', () => {
    expect(files.flatMap(findings)).toEqual([]);
  });

  it('would notice one (the check bites)', () => {
    const probe = ts.createSourceFile('probe.tsx', '<b aria-label="Copy">Copied</b>', ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    let texts = 0;
    ts.forEachChild(probe, function walk(node) {
      if (ts.isJsxText(node) && node.text.trim() !== '') texts += 1;
      ts.forEachChild(node, walk);
    });
    expect(texts).toBe(1);
  });
});
