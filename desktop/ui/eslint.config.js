// ESLint flat config. The rules that carry the project's front-end policy are the last block of
// each section: no network API outside tests and the fixture build, no user-visible literal in JSX,
// no `Intl` formatter built outside `src/lib/intl.ts`, no default exports. See docs/development.md
// ("Desktop") for the gate that runs this.
import js from '@eslint/js';
import { defineConfig, globalIgnores } from 'eslint/config';
import jsxA11y from 'eslint-plugin-jsx-a11y';
import react from 'eslint-plugin-react';
import reactHooks from 'eslint-plugin-react-hooks';
import globals from 'globals';
import tseslint from 'typescript-eslint';

const NETWORK_GLOBALS = ['fetch', 'XMLHttpRequest', 'WebSocket', 'EventSource'].map((name) => ({
  name,
  message: 'The webview talks to the shell through typed commands only (the IbApi); no network API.',
}));

// A string literal in a prop that a person reads or hears belongs in the i18n catalog.
const READABLE_PROPS = '/^(aria-label|aria-description|aria-placeholder|aria-roledescription|aria-valuetext|title|alt|placeholder)$/';

// A formatter is built once per locale and options in `src/lib/intl.ts`; building one per figure costs
// 10-25 us a time, and a screen shows hundreds of figures per dashboard tick.
const INTL_BUILDERS = '/^(NumberFormat|DateTimeFormat|ListFormat|PluralRules|RelativeTimeFormat|Collator)$/';
const INTL_MESSAGE = 'Build an Intl formatter through src/lib/intl.ts (one kept object per locale and options), not here.';
const TO_LOCALE = '/^toLocale(Date|Time)?String$/';

const LITERAL_PROPS = [
  {
    selector: `JSXAttribute[name.name=${READABLE_PROPS}] > Literal`,
    message: 'User-visible text comes from the i18n catalog, not from a literal in the component.',
  },
  {
    selector: `JSXAttribute[name.name=${READABLE_PROPS}] > JSXExpressionContainer > Literal`,
    message: 'User-visible text comes from the i18n catalog, not from a literal in the component.',
  },
];

const INTL_CONSTRUCTIONS = [
  {
    selector: `:matches(NewExpression, CallExpression)[callee.object.name='Intl'][callee.property.name=${INTL_BUILDERS}]`,
    message: INTL_MESSAGE,
  },
  {
    // `toLocaleString` and its two kin build a formatter on every call.
    selector: `CallExpression[callee.property.name=${TO_LOCALE}]`,
    message: INTL_MESSAGE,
  },
];

export default defineConfig([
  globalIgnores(['dist', 'dist-fixture', 'playwright-report', 'test-results', 'node_modules']),

  {
    files: ['**/*.{ts,tsx}'],
    extends: [
      js.configs.recommended,
      tseslint.configs.strictTypeChecked,
      tseslint.configs.stylisticTypeChecked,
      react.configs.flat.recommended,
      react.configs.flat['jsx-runtime'],
      // Keep the project's hook checks independent of the optional React Compiler rules.
      {
        plugins: { 'react-hooks': reactHooks },
        rules: { 'react-hooks/rules-of-hooks': 'error', 'react-hooks/exhaustive-deps': 'warn' },
      },
      jsxA11y.flatConfigs.strict,
    ],
    languageOptions: {
      globals: globals.browser,
      parserOptions: {
        project: ['./tsconfig.json', './tsconfig.node.json'],
        tsconfigRootDir: import.meta.dirname,
      },
    },
    settings: { react: { version: 'detect' } },
    rules: {
      'react/jsx-no-literals': ['error', { noStrings: true, allowedStrings: [], ignoreProps: true }],
      'react/no-danger': 'error',
      'no-restricted-globals': ['error', ...NETWORK_GLOBALS],
      'no-restricted-syntax': ['error', ...LITERAL_PROPS, ...INTL_CONSTRUCTIONS],
      'no-eval': 'error',
      'no-implied-eval': 'error',
      'no-restricted-exports': ['error', { restrictDefaultExports: { direct: true, named: true, defaultFrom: true } }],
    },
  },

  // Tests, the fixture build, the browser specs and the tools may use the network API and defaults.
  {
    files: ['**/*.test.{ts,tsx}', 'e2e/**', 'tools/**', 'src/api/fixtureApi.ts', 'src/api/scenarios/**'],
    rules: { 'no-restricted-globals': 'off' },
  },

  // The kept formatters are built in `lib/intl.ts`; a test builds its own to compare against.
  {
    files: ['src/lib/intl.ts', '**/*.test.{ts,tsx}', 'e2e/**'],
    rules: { 'no-restricted-syntax': ['error', ...LITERAL_PROPS] },
  },

  // Tool configs and the design-token mapping (copied from the design system) have default exports.
  {
    files: ['*.config.ts', 'e2e/playwright.config.ts', 'src/styles/tailwind.tokens.ts'],
    rules: { 'no-restricted-exports': 'off' },
  },

  // Node scripts: plain JavaScript, no type information.
  {
    files: ['**/*.{js,mjs}'],
    extends: [js.configs.recommended],
    languageOptions: { globals: globals.node },
  },
  {
    files: ['eslint.config.js'],
    rules: { 'no-restricted-exports': 'off' },
  },
]);
