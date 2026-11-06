// The prose of the specimen page: section titles, descriptions, captions and the reference tables.
// It documents the design system for people who build the app; it is English on purpose and is not
// product copy, so it does not go through the catalogs. Everything a component *shows* (labels,
// states, helpers, tooltips) is in copy.ts, in English and German.

export interface DocSection {
  readonly id: string;
  readonly title: string;
  readonly lede: string;
}

export const PAGE = {
  title: 'Calm Pro',
  lede: 'The Inference Brain design system, derived from direction B. Tokens live in `tokens.css`, the Tailwind mapping in `tailwind.tokens.ts`, the rules in `design-system.md`. Every component below is drawn with those tokens only, by the components the app ships. Copy on this page is placeholder text; product strings come from the catalogs.',
  breadcrumb: ['Design system', 'Calm Pro'],
} as const;

export const SECTIONS: readonly DocSection[] = [
  { id: 'principles', title: 'Principles', lede: 'What makes it Calm Pro. Each rule is testable on a screenshot.' },
  {
    id: 'colour',
    title: 'Colour',
    lede: 'All values per theme. The live swatch follows the theme switch above; the dark and light columns always show both. Data series were validated for colour-vision deficiency (adjacent pairs, Machado 2009): worst delta E 9.5 dark, 12.4 light; the first three slots pass all-pairs.',
  },
  {
    id: 'type',
    title: 'Typography',
    lede: 'Inter for everything, Geist Mono only for strings a person copies or types exactly. Both SIL OFL 1.1, bundled offline. Default glyph set: no `cv11`, no `ss01`.',
  },
  {
    id: 'space',
    title: 'Space, shape, elevation, focus',
    lede: 'A 4 px grid. 2, 6 and 10 exist only inside controls. More space above a heading than below it.',
  },
  {
    id: 'motion',
    title: 'Motion',
    lede: 'Motion reports state; it never decorates. Nothing animates on page load. Loops pause when the window is hidden and stop under reduced motion.',
  },
  {
    id: 'icons',
    title: 'Icons',
    lede: 'Lucide (ISC, shadcn’s default set) at a 1.5 px stroke that does not scale with the icon. 16 px default, 14 px inside dense rows and info buttons, 20 px for empty states. Icons take `currentColor`; they are never coloured for decoration.',
  },
  {
    id: 'states',
    title: 'Model states',
    lede: 'Seven states, each a distinct silhouette plus a label. Only ready and failed carry colour. Labels here are placeholders; the strings live in the catalogs.',
  },
  {
    id: 'dataviz',
    title: 'Data',
    lede: 'Charts are quiet: hairline grid, ticks at the right edge, labels only at the ends, one 2 px line, a fading wash, an end dot with a surface ring. Hover adds a crosshair and a tooltip. Memory is drawn as rails and fit bars at a fixed scale.',
  },
  {
    id: 'controls',
    title: 'Controls',
    lede: 'Controls share four heights (22, 26, 30, 36) and draw their states the same way: hover is a wash or a stronger line, pressed a deeper wash, focus the iris ring, disabled 45 % opacity.',
  },
  {
    id: 'content',
    title: 'Content',
    lede: 'Cards hold one job each and never nest. Rows are the default container for lists of things.',
  },
  {
    id: 'overlays',
    title: 'Overlays',
    lede: 'Things that float carry the pop shadow and escape their container (portal). Side panel for detail, dialog for a protected decision, toasts for outcomes that happen while you look elsewhere. The command palette and the navigation states belong to the app shell.',
  },
  {
    id: 'layout',
    title: 'Layout',
    lede: 'A 240 px sidebar on the window ground, one inset panel (8 px gutter, 12 px radius), a 48 px top bar, content capped at 1260 px. Breakpoints are CSS px after Windows scaling, so 1920 × 1080 at 150 % behaves like 1280 × 720.',
  },
  {
    id: 'a11y',
    title: 'Accessibility',
    lede: 'Text ≥ 4.5:1 (table in Colour). Glyphs and focus ring ≥ 3:1. State never by colour alone. Every action reachable by keyboard.',
  },
  {
    id: 'copy',
    title: 'Copy layer',
    lede: 'Components never contain strings. Every label, state name, helper and error comes from the catalogs (EN and DE) by key. The wording of Simple mode is decided separately; the words on this page are placeholders that show length and tone, not decisions.',
  },
];

export const PRINCIPLES: readonly { readonly title: string; readonly text: string }[] = [
  {
    title: 'Colour is a verdict',
    text: 'Green means ready or fits, red means failed or does not fit, amber means look twice. Everything else is ink on near-black or white. Iris is the one accent, for focus, selection and the live line.',
  },
  {
    title: 'Shape carries state',
    text: 'Every state has its own glyph silhouette and a text label. Grayscale, colour-blind and Windows contrast themes lose nothing.',
  },
  {
    title: 'One message per header',
    text: 'The page head states one fact: the model, its state, three facts after it. Actions sit right. No tinted stat tiles.',
  },
  {
    title: 'Hairlines, not boxes',
    text: 'Depth comes from three near-black steps and 1 px lines. Shadows only for things that float.',
  },
  {
    title: 'Numbers align and hold still',
    text: 'Live and columnar figures use tabular digits. Estimates say they are estimates.',
  },
  {
    title: 'Expert adds, never replaces',
    text: 'Expert controls appear below the Simple ones in the same place. Simple users never meet a flag.',
  },
];

export const COLOUR = {
  contrastTitle: 'Text contrast (WCAG 2)',
  contrastNote: 'Every text tier clears 4.5:1 on every surface it can sit on, in both themes.',
  tableHead: ['Live', 'Token', 'Dark', 'Light', 'Role'],
  contrastHead: ['Text token', 'on ground', 'on panel', 'on surface', 'on surface-2', 'on field'],
} as const;

export interface TypeRow {
  readonly name: string;
  readonly meta: readonly [string, string];
}

export const TYPE_ROWS: readonly TypeRow[] = [
  { name: 'display', meta: ['44 / 48 · 500 · −0.035 em', 'One hero figure per view'] },
  { name: 'xl', meta: ['20 / 28 · 600 · −0.018 em', 'Page title'] },
  { name: 'lg', meta: ['16 / 24 · 600 · −0.012 em', 'Side panel, dialog, empty-state title'] },
  { name: 'md', meta: ['14 / 20 · 500', 'Model name in rows and cards, palette query'] },
  { name: 'sm · 600', meta: ['13 / 20 · 600', 'Card and section headings'] },
  { name: 'sm · 500', meta: ['13 / 20 · 500', 'Buttons, nav, labels, emphasised values'] },
  { name: 'sm', meta: ['13 / 20 · 400 · −0.003 em', 'Body and every control'] },
  { name: 'xs', meta: ['12 / 18 · 400 or 500', 'Meta, helper, tags, table header, legend'] },
  { name: '2xs', meta: ['11 / 16 · 400 or 500', 'Axis ticks, slider ticks, kbd, override badge'] },
  { name: 'code', meta: ['Geist Mono 12 / 20 · 400', 'Addresses, ids, tokens, paths, flags, repo slugs'] },
];

export const TYPE_NOTES = {
  tabularTitle: 'Tabular for columns and live values',
  tabularCaption:
    '`font-variant-numeric: tabular-nums`. Every digit has the width of 0, so columns line up and a ticking value does not shake.',
  literalTitle: 'Mono is for literals, not for numbers',
  literalCaptions: ['copyable id: mono', 'a measurement: sans, tabular', 'a quant name is a label: sans'],
} as const;

export const SPACE = {
  spacingCaption:
    'Card padding 16 · card gap 20 (16 compact) · page head to content 24 · section gap in side panel 24 · content padding 40 / 28 / 20.',
  radiiCaption: 'Nested corners are concentric: outer radius = inner radius + padding (segmented track 8 = item 6 + 2).',
  radii: [
    ['sm 4', 'kbd, tag'],
    ['md 6', 'button, input'],
    ['lg 8', 'track, toast'],
    ['xl 12', 'panel, card'],
    ['full', 'pill, toggle'],
  ],
  elevationTitle: 'Elevation',
  elevationNote: 'Flat by default. Depth is tonal; shadows only for what floats.',
  levels: ['0 · ground', '1 · panel, hairline', '2 · card, top highlight', '3 · side panel', '4 · popover, toast'],
  shadows: [
    ['--ib-hi', 'Top highlight on raised controls and cards'],
    ['--ib-shadow-seg', 'Selected segment'],
    ['--ib-shadow-thumb', 'Slider and toggle thumb'],
    ['--ib-shadow-drawer', 'Side panel edge'],
    ['--ib-shadow-pop', 'Floating: tooltip, menu, palette, toast'],
  ],
  focusTitle: 'Focus',
  focusNote: '2 px iris outline, 1 px offset, on everything focusable. Text fields swap it for an iris border plus a 3 px halo.',
} as const;

export const MOTION = {
  head: ['Token', 'Value', 'Use'],
  rows: [
    ['--ib-duration-fast', '120 ms', 'Hover, press, tooltip fade, copy check swap'],
    ['--ib-duration-moderate', '220 ms', 'Side panel, palette, toast enter (ease-out)'],
    ['--ib-duration-exit', '160 ms', 'Anything leaving (ease-in)'],
    ['--ib-duration-spin', '1100 ms', 'One turn of loading / restoring glyph, linear'],
    ['--ib-duration-pulse', '1600 ms', 'Skeleton breathing'],
    ['--ib-ease-out', '.2 .8 .2 1', 'Enter, move'],
    ['--ib-ease-in', '.4 0 1 1', 'Exit'],
  ],
  pauseTitle: 'Pause contract',
  pauseText:
    'Hyprland does not fire `visibilitychange` on a workspace switch, so the app sets `<html data-window="hidden">` from window events and every CSS animation pauses. JS tickers read the same flag.',
} as const;

export const ICONS = {
  glyphNote: 'Model-state glyphs are not Lucide: they are the custom set below, drawn on the same 16 px grid at 1.5 px.',
  sizes: [12, 14, 16, 20],
} as const;

export const STATES = {
  head: ['Glyph', 'Pill', 'Page head status line', 'Colour', 'Motion', 'Rule'],
  colours: ['--ib-fg-3', '--ib-fg-2', '--ib-fg-2', '--ib-good', '--ib-fg-2', '--ib-fg-2', '--ib-bad'],
  motions: ['none', 'rotates 1.1 s', 'rotates 1.1 s', 'none', 'none', 'none', 'none'],
  rules: [
    'No model chosen yet. The API rows say when they will work.',
    'Progress lives in the text (62 %), never only in the glyph.',
    'Ready is reported only after the prompt cache is warm.',
    'The only green state. Serves requests.',
    'GPU memory released, cache saved.',
    'Another app holds a lease. Not a fault, so not coloured.',
    'Label names the cause; the action names the recovery.',
  ],
  supportingTitle: 'Supporting glyphs',
  supportingNote: 'Not lifecycle states: placement and inventory.',
  supportingCaptions: ['plain ring · fg-3', 'arc = progress, no spin', 'half disc', 'Lucide triangle · warn'],
  footerTitle: 'In the sidebar footer',
  footerNote: 'The live model, always visible.',
} as const;

export const DATA = {
  liveTitle: 'Live chart and resources',
  liveNote: 'The Home pair, as it ships.',
  emptyCaption: 'Axes stay, the line goes, one sentence in fg-3 says why. Never a fake flat line.',
  sparkCaption: 'Only beside the number it explains. 1.5 px iris line, no axis, end dot r 2.5. Never a stand-in for content.',
  progressCaption: 'Neutral fill (fg-2): progress is not a verdict. Percent and size always in text.',
  seriesCaption:
    'Two or more series switch from iris to series-1…5 in fixed order. The legend always shows and carries the latest values. Text stays in ink colours. One y-axis, never two.',
  paletteTitle: 'Series palette',
  paletteMeta: 'validated, fixed order',
  paletteNames: ['1 periwinkle', '2 copper', '3 teal', '4 orchid', '5 olive'],
  paletteCaption:
    'Status colours (good, warn, bad) are never a series. A sixth series folds into “Other” in mem-engine gray. Scatter or small multiples: three series at most (all-pairs validated).',
  memoryColoursTitle: 'Memory segment colours',
  memoryColours: [
    ['weights', 'Weights · series-1', 'mem-weights'],
    ['cache', 'Context cache · series-2', 'mem-cache'],
    ['engine', 'Engine buffers', 'mem-engine'],
    ['other', 'Other apps', 'mem-other'],
    ['offload', 'Weights in system RAM', 'mem-offload'],
    ['over', 'Over capacity', 'mem-over'],
  ],
  railTitle: 'Memory rail states',
  railNote: 'Component breakdown of one memory pool. 8 px, 2 px gaps, legend with values.',
  fitTitle: 'Fit bar',
  fitNote: 'Placement of a whole model at one fixed scale (0–128 GB) with a tick at the GPU’s size, so rows compare directly.',
} as const;

export const CONTROLS = {
  buttonsTitle: 'Buttons',
  buttonsNote: 'Primary is ink, not colour. One primary per view. Danger keeps its meaning in the text colour.',
  buttonColumns: ['Default', 'Hover', 'Pressed', 'Focus', 'Disabled', 'Busy'],
  buttonRows: ['Primary', 'Secondary', 'Ghost', 'Danger'],
  buttonsCaption:
    'Icon buttons: 30 (26 in dense rows), always with an accessible name and a tooltip. Busy keeps the width and the label; the leading icon becomes the loading glyph.',
  fieldsTitle: 'Fields',
  fieldsNote: 'Label above, hint under the label, message under the control. Errors name the problem and the fix.',
  segmentedTitle: 'Segmented control and mode tabs',
  segmentedNote: 'Segments pick one value; tabs switch a view. Arrow keys move inside both.',
  segmentedRows: ['md · 30', 'focus, disabled', 'block', 'German length', 'sm · 26', 'Simple / Expert'],
  segmentedCaptions: ['selected \u00b7 hover on Q4_0', 'focus on Quality \u00b7 Speed disabled'],
  sliderTitle: 'Slider with tick labels',
  sliderNote: 'Snaps to named stops. The value is written out in the header, the active tick turns fg.',
  sliderCaptions: ['Overridden: disabled + badge', 'focus', 'hover'],
  toggleTitle: 'Toggle and checkbox',
  toggleNote: 'Binary settings that apply at once use the toggle; a setting that needs a Save is a checkbox.',
} as const;

export const CONTENT = {
  headTitle: 'Page head',
  headNote: 'One message: the subject, its state, three facts. Actions right, all 30 px.',
  connectTitle: 'Card · key-value rows · token field',
  connectNote: 'The Connect card: what a person copies into their own app.',
  connectCaption:
    'Values stay copyable while not serving; they dim to fg-3. Copy swaps to a green check for 1.4 s and announces “Copied” politely. The token is masked by default; reveal is a pressed toggle and the real token is copied by the shell.',
  tagsTitle: 'Tags · engine badge · status pill · kbd',
  tagsRows: ['Tags', 'Engine badge', 'Status pill', 'Override, kbd'],
  tagsCaption: 'Engines get no colour of their own. Identity is the name; state is a glyph. “Loaded” is a status pill, never a green tag.',
  cardsTitle: 'Card states',
  cardsNote: 'Loading is a skeleton in the shape of the content. Empty teaches the next step.',
  rowsTitle: 'Model rows',
  rowsNote: 'Default container for models. Group headers, a fixed-scale fit bar, the verdict in words.',
  cardTitle: 'Model card',
  cardNote: 'Only for a short curated set (six or fewer), such as first-run suggestions in Simple mode. Lists use rows.',
  optionsTitle: 'Option cards · locked option · counters · reason · command line',
  optionsNote: 'The building blocks of the preflight dialog, the wizard and the expert view.',
} as const;

export const OVERLAYS = {
  sheetTitle: 'Side panel',
  sheetNote:
    '560 px from the right edge, under the top bar. The list behind dims. Esc, the close button or a click on the dimmed list closes it and returns focus to the row.',
  sheetBlockedCaption: 'Footer, blocked: the reason replaces the summary; the primary action disables, it does not disappear.',
  liveTitle: 'Live overlays',
  liveNote: 'The real components, portalled: open them and press Esc.',
  toastTitle: 'Toast',
  toastNote: 'Bottom right, 16 px in, newest on top.',
  toastCaption: 'Neutral and good dismiss after 5 s; warn and bad stay until dismissed. Timers pause on hover, on focus and while the window is hidden.',
  tooltipTitle: 'Tooltip and info bubble',
  tooltipNote: 'Shown after 300 ms hover or on focus.',
  noteTitle: 'Note',
  emptyTitle: 'Empty state',
  emptyNote: 'Page level. One sentence of what this place is for, one action.',
} as const;

export const LAYOUT = {
  diagrams: [
    { columns: '24% 1fr', label: '1280 × 800', meta: 'regular · pad 28 · rail 300', kind: 'rail' },
    { columns: '17% 1fr', label: '1920 × 1080', meta: 'wide · pad 40 · rail 340 · centred', kind: 'wide' },
    { columns: '26% 1fr', label: '960 – 1099', meta: 'compact · single column · pad 20', kind: 'compact' },
    { columns: '7% 1fr', label: '800 – 959', meta: 'sidebar becomes a 56 px icon rail · minimum window 800 × 520', kind: 'icons' },
  ],
  boxes: {
    sidebar: 'Sidebar 240',
    sidebarRail: '56',
    topBar: 'Top bar 48',
    main: 'Main',
    mainFluid: 'Main \u00b7 fluid',
    mainMax: 'Main \u00b7 max 1260 total',
    rail300: 'Rail 300',
    rail340: 'Rail 340',
    stack: 'Rail cards stack below',
    overlay: 'Side panel: min(560, width \u2212 48), overlays',
  },
  scalingTitle: 'Windows display scaling',
  scalingNote: 'The CSS viewport the app actually gets.',
  scalingHead: ['Screen', '100 %', '125 %', '150 %', '175 %', '200 %'],
  scalingRows: [
    ['2560 × 1440', '2560 · xwide', '2048 · xwide', '1707 · wide', '1463 · wide', '1280 · regular'],
    ['1920 × 1080', '1920 · xwide', '1536 · wide', '1280 · regular', '1097 · compact', '960 · compact'],
    ['1366 × 768', '1366 · regular', '1093 · compact', '911 · rail', 'below minimum', 'below minimum'],
    ['1280 × 800', '1280 · regular', '1024 · compact', '853 · rail', 'below minimum', 'below minimum'],
  ],
  scalingCaption:
    'Hairlines stay 1 CSS px and may render 1.25–1.75 device px; never use 0.5 px. Charts snap gridlines to device pixels: `round(y · dpr) / dpr + 0.5 / dpr`.',
} as const;

export const A11Y = {
  keysHead: ['Keys', 'Does'],
  contrastTitle: 'More contrast',
  contrastNote: '`prefers-contrast: more`, or the app’s own setting, raises lines to ≥ 3:1 and lifts fg-3.',
  motionTitle: 'Reduced motion',
  motionText:
    'Durations collapse to 0. Loading glyphs stand still (the label already says Loading and the percent). The side panel appears without sliding.',
} as const;

export const COPY_LAYER = {
  rows: ['EN', 'DE (+30 %)'],
  caption:
    'No fixed widths on text. Buttons and segments grow; table cells truncate with a tooltip; numbers use the UI locale (27,4 GB in German).',
} as const;
