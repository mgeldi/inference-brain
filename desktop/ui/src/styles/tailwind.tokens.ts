/**
 * Inference Brain · Calm Pro: Tailwind mapping of tokens.css
 *
 * Every key below points at a CSS custom property from tokens.css, so the
 * theme switches by swapping variables, never by `dark:` variants.
 * Rule: Tailwind key = token name without the `--ib-` prefix
 *   (`--ib-surface-2` → `bg-surface-2`, `--ib-fg-3` → `text-fg-3`).
 * The shadcn/ui keys (background, card, accent, ring, chart-1 …) point at the
 * shadcn bridge variables, which tokens.css defines in terms of --ib-*.
 *
 * Tailwind v4 (CSS-first), either:
 *   a) @import "tailwindcss"; @import "./tokens.css"; @config "./tailwind.config.ts";
 *      with  export default { theme: { extend: calmPro } }
 *   b) paste the output of themeCss() into your main CSS as an `@theme inline` block.
 * Tailwind v3: `presets: [{ theme: { extend: calmPro } }]`.
 *
 * Opacity modifiers (`bg-iris/20`) work in v4 (color-mix). In v3 they do not
 * work on var() colours; use the -soft tokens instead, which exist for that.
 *
 * When `npx shadcn init` writes its own :root / .dark variable blocks into
 * globals.css, delete them and import tokens.css instead.
 */

export const colors = {
  // surfaces
  ground: 'var(--ib-ground)',
  panel: 'var(--ib-panel)',
  surface: 'var(--ib-surface)',
  'surface-2': 'var(--ib-surface-2)',
  field: 'var(--ib-field)',
  hover: 'var(--ib-hover)',
  press: 'var(--ib-press)',
  scrim: 'var(--ib-scrim)',
  dimmer: 'var(--ib-dimmer)',
  // borders
  line: 'var(--ib-line)',
  'line-strong': 'var(--ib-line-strong)',
  'line-hover': 'var(--ib-line-hover)',
  'line-field': 'var(--ib-line-field)',
  // text
  fg: 'var(--ib-fg)',
  'fg-2': 'var(--ib-fg-2)',
  'fg-3': 'var(--ib-fg-3)',
  // accent and ink
  iris: 'var(--ib-iris)',
  'iris-soft': 'var(--ib-iris-soft)',
  'primary-hover': 'var(--ib-primary-hover)',
  'on-primary': 'var(--ib-on-primary)',
  // semantic
  good: 'var(--ib-good)',
  'good-fg': 'var(--ib-good-fg)',
  'good-soft': 'var(--ib-good-soft)',
  warn: 'var(--ib-warn)',
  'warn-fg': 'var(--ib-warn-fg)',
  'warn-soft': 'var(--ib-warn-soft)',
  bad: 'var(--ib-bad)',
  'bad-fg': 'var(--ib-bad-fg)',
  'bad-soft': 'var(--ib-bad-soft)',
  info: 'var(--ib-info)',
  // data
  'series-1': 'var(--ib-series-1)',
  'series-2': 'var(--ib-series-2)',
  'series-3': 'var(--ib-series-3)',
  'series-4': 'var(--ib-series-4)',
  'series-5': 'var(--ib-series-5)',
  'mem-weights': 'var(--ib-mem-weights)',
  'mem-cache': 'var(--ib-mem-cache)',
  'mem-engine': 'var(--ib-mem-engine)',
  'mem-other': 'var(--ib-mem-other)',
  'mem-offload': 'var(--ib-mem-offload)',
  'mem-free': 'var(--ib-mem-free)',
  'mem-over': 'var(--ib-mem-over)',
  'mem-mark': 'var(--ib-mem-mark)',

  // shadcn/ui bridge (same names shadcn's components use)
  background: 'var(--background)',
  foreground: 'var(--foreground)',
  card: 'var(--card)',
  'card-foreground': 'var(--card-foreground)',
  popover: 'var(--popover)',
  'popover-foreground': 'var(--popover-foreground)',
  primary: 'var(--primary)',
  'primary-foreground': 'var(--primary-foreground)',
  secondary: 'var(--secondary)',
  'secondary-foreground': 'var(--secondary-foreground)',
  muted: 'var(--muted)',
  'muted-foreground': 'var(--muted-foreground)',
  accent: 'var(--accent)', // a hover surface in shadcn, NOT the iris accent
  'accent-foreground': 'var(--accent-foreground)',
  destructive: 'var(--destructive)',
  border: 'var(--border)',
  input: 'var(--input)',
  ring: 'var(--ring)',
  'chart-1': 'var(--chart-1)',
  'chart-2': 'var(--chart-2)',
  'chart-3': 'var(--chart-3)',
  'chart-4': 'var(--chart-4)',
  'chart-5': 'var(--chart-5)',
  sidebar: 'var(--sidebar)',
  'sidebar-foreground': 'var(--sidebar-foreground)',
  'sidebar-primary': 'var(--sidebar-primary)',
  'sidebar-primary-foreground': 'var(--sidebar-primary-foreground)',
  'sidebar-accent': 'var(--sidebar-accent)',
  'sidebar-accent-foreground': 'var(--sidebar-accent-foreground)',
  'sidebar-border': 'var(--sidebar-border)',
  'sidebar-ring': 'var(--sidebar-ring)',
} as const;

export const fontFamily = {
  sans: ['var(--ib-font-sans)'],
  mono: ['var(--ib-font-mono)'],
} as const;

type Size = [string, { lineHeight: string; letterSpacing: string }];
const size = (n: string): Size => [
  `var(--ib-text-${n})`,
  { lineHeight: `var(--ib-text-${n}--line-height)`, letterSpacing: `var(--ib-text-${n}--letter-spacing)` },
];

/** 13 px is the UI body size and is called `sm`, so shadcn's `text-sm` lands on it. */
export const fontSize = {
  '2xs': size('2xs'), // 11/16  kbd, chart ticks, override badge
  xs: size('xs'), //     12/18  meta, helper, tags, table header, legend
  sm: size('sm'), //     13/20  body and every control
  base: size('sm'), //   alias: shadcn Input uses text-base below md
  md: size('md'), //     14/20  model name in rows, palette query
  lg: size('lg'), //     16/24  side panel and dialog titles, empty-state title
  xl: size('xl'), //     20/28  page title
  display: size('display'), // 44/48  the one hero figure per view
  code: size('code'), // 12/20  with font-mono: copyable literals
} as const;

export const fontWeight = {
  normal: 'var(--ib-weight-regular)',
  medium: 'var(--ib-weight-medium)',
  semibold: 'var(--ib-weight-semibold)',
} as const;

/** Tailwind's own 4 px spacing scale is the grid; these are the named layout sizes. */
export const spacing = {
  'panel-inset': 'var(--ib-panel-inset)',
  'content-x': 'var(--ib-content-pad-x)',
  'content-top': 'var(--ib-content-pad-top)',
  gap: 'var(--ib-gap)',
} as const;

export const width = {
  sidebar: 'var(--ib-sidebar-w)',
  'sidebar-rail': 'var(--ib-sidebar-w-rail)',
  rail: 'var(--ib-rail-w)',
  drawer: 'var(--ib-drawer-w)',
  palette: 'var(--ib-palette-w)',
  toast: 'var(--ib-toast-w)',
} as const;

export const maxWidth = {
  content: 'var(--ib-content-max)',
} as const;

export const height = {
  topbar: 'var(--ib-topbar-h)',
  'control-xs': 'var(--ib-h-xs)',
  'control-sm': 'var(--ib-h-sm)',
  'control-md': 'var(--ib-h-md)',
  'control-lg': 'var(--ib-h-lg)',
  'row-nav': 'var(--ib-row-nav)',
  'row-head': 'var(--ib-row-head)',
  'row-kv': 'var(--ib-row-kv)',
  'row-list': 'var(--ib-row-list)',
  chart: 'var(--ib-chart-h)',
} as const;

export const borderRadius = {
  sm: 'var(--ib-radius-sm)', //   4
  md: 'var(--ib-radius-md)', //   6
  lg: 'var(--ib-radius-lg)', //   8
  xl: 'var(--ib-radius-xl)', //   12
  full: 'var(--ib-radius-full)',
} as const;

export const boxShadow = {
  hi: 'var(--ib-hi)',
  seg: 'var(--ib-shadow-seg)',
  thumb: 'var(--ib-shadow-thumb)',
  drawer: 'var(--ib-shadow-drawer)',
  pop: 'var(--ib-shadow-pop)',
  'field-halo': 'var(--ib-field-halo)',
  'field-halo-bad': 'var(--ib-field-halo-bad)',
} as const;

export const transitionDuration = {
  fast: 'var(--ib-duration-fast)',
  moderate: 'var(--ib-duration-moderate)',
  exit: 'var(--ib-duration-exit)',
} as const;

export const transitionTimingFunction = {
  out: 'var(--ib-ease-out)',
  in: 'var(--ib-ease-in)',
} as const;

export const keyframes = {
  'ib-spin': { to: { transform: 'rotate(360deg)' } },
  'ib-pulse': { '50%': { opacity: '0.5' } },
  'ib-enter': { from: { opacity: '0', transform: 'translateY(8px)' } },
  'ib-drawer-in': { from: { transform: 'translateX(100%)' } },
} as const;

export const animation = {
  spin: 'ib-spin var(--ib-duration-spin) linear infinite',
  pulse: 'ib-pulse var(--ib-duration-pulse) ease-in-out infinite',
  enter: 'ib-enter var(--ib-duration-moderate) var(--ib-ease-out)',
  'drawer-in': 'ib-drawer-in var(--ib-duration-moderate) var(--ib-ease-out)',
} as const;

export const zIndex = {
  sticky: 'var(--ib-z-sticky)',
  dimmer: 'var(--ib-z-dimmer)',
  drawer: 'var(--ib-z-drawer)',
  popover: 'var(--ib-z-popover)',
  scrim: 'var(--ib-z-scrim)',
  toast: 'var(--ib-z-toast)',
  tooltip: 'var(--ib-z-tooltip)',
} as const;

/** CSS px after display scaling. Below `regular` is the compact tier (800–1099). */
export const screens = {
  rail: { max: '959px' }, // sidebar collapses to the 56 px icon rail
  regular: '1100px',
  wide: '1440px',
  xwide: '1800px',
} as const;

/** `theme.extend` for v3 presets and v4 `@config`. */
export const calmPro = {
  colors,
  fontFamily,
  fontSize,
  fontWeight,
  spacing,
  width,
  maxWidth,
  height,
  borderRadius,
  boxShadow,
  transitionDuration,
  transitionTimingFunction,
  keyframes,
  animation,
  zIndex,
  screens,
} as const;

export default calmPro;

/**
 * Tailwind v4 `@theme inline { … }` block for the CSS-first setup.
 * Covers the namespaces v4 reads from CSS; keyframes stay in CSS.
 */
export function themeCss(): string {
  const lines: string[] = [];
  for (const [k, val] of Object.entries(colors)) lines.push(`  --color-${k}: ${val};`);
  lines.push(`  --font-sans: ${fontFamily.sans[0]};`, `  --font-mono: ${fontFamily.mono[0]};`);
  for (const [k, [fs, meta]] of Object.entries(fontSize)) {
    lines.push(`  --text-${k}: ${fs};`, `  --text-${k}--line-height: ${meta.lineHeight};`, `  --text-${k}--letter-spacing: ${meta.letterSpacing};`);
  }
  for (const [k, val] of Object.entries(fontWeight)) lines.push(`  --font-weight-${k}: ${val};`);
  for (const [k, val] of Object.entries(borderRadius)) lines.push(`  --radius-${k}: ${val};`);
  for (const [k, val] of Object.entries(boxShadow)) lines.push(`  --shadow-${k}: ${val};`);
  for (const [k, val] of Object.entries(transitionTimingFunction)) lines.push(`  --ease-${k}: ${val};`);
  for (const [k, val] of Object.entries(animation)) lines.push(`  --animate-${k}: ${val};`);
  lines.push('  --spacing: 4px;');
  for (const [k, val] of Object.entries(screens)) if (typeof val === 'string') lines.push(`  --breakpoint-${k}: ${val};`);
  return `@theme inline {\n${lines.join('\n')}\n}\n`;
}
