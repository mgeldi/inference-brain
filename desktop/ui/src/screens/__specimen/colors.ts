// The colour tokens as DESIGN.md lists them: token, dark value, light value, role. Generated once from the
// "Colors" table of docs/development/design-system.md; tokens.css wins if they ever disagree (the
// specimen reads the live value from the page, the two columns are for reference).

export interface ColorRow {
  readonly token: string;
  readonly dark: string;
  readonly light: string;
  readonly role: string;
}

export interface ColorGroup {
  readonly title: string;
  readonly rows: readonly ColorRow[];
}

export const COLOR_GROUPS: readonly ColorGroup[] = [
  {
    title: 'Surfaces',
    rows: [
      { token: '--ib-ground', dark: '#08090A', light: '#F1F1F3', role: 'Window ground: sidebar and the gutter around the panel' },
      { token: '--ib-panel', dark: '#0F1012', light: '#FFFFFF', role: 'The inset content panel; drawers; table headers' },
      { token: '--ib-surface', dark: '#141518', light: '#FAFAFB', role: 'Cards, lists, the command field, chart surface' },
      { token: '--ib-surface-2', dark: '#1A1B1F', light: '#F3F3F5', role: 'Controls: secondary button, segmented track, kbd, tooltip, menu' },
      { token: '--ib-field', dark: '#0B0C0E', light: '#FFFFFF', role: 'Text-field fill: one step recessed in dark, white in light' },
      { token: '--ib-hover', dark: 'rgb(255 255 255 / 0.035)', light: 'rgb(17 17 19 / 0.035)', role: 'Hover wash on any surface (rows, nav, ghost buttons)' },
      { token: '--ib-press', dark: 'rgb(255 255 255 / 0.06)', light: 'rgb(17 17 19 / 0.06)', role: 'Pressed wash; highlighted menu item' },
      { token: '--ib-scrim', dark: 'rgb(0 0 0 / 0.45)', light: 'rgb(17 17 19 / 0.28)', role: 'Behind the command palette and modal dialogs' },
      { token: '--ib-dimmer', dark: 'rgb(8 9 10 / 0.35)', light: 'rgb(241 241 243 / 0.35)', role: 'Over the list while a side panel is open' },
    ],
  },
  {
    title: 'Borders',
    rows: [
      { token: '--ib-line', dark: '#1E1F23', light: '#E9E9EC', role: 'Hairline: card edges, row dividers, gridlines' },
      { token: '--ib-line-strong', dark: '#2A2B30', light: '#DCDCE1', role: 'Control borders, tags, pills, popover ring, crosshair' },
      { token: '--ib-line-hover', dark: '#4D4F56', light: '#AEAFB5', role: 'Hover border on secondary buttons and fields' },
      { token: '--ib-line-field', dark: '#313238', light: '#D3D4DA', role: 'Text-field and toggle-track boundary (raised under prefers-contrast)' },
    ],
  },
  {
    title: 'Text',
    rows: [
      { token: '--ib-fg', dark: '#EDEEF0', light: '#111113', role: 'Primary text, values, titles' },
      { token: '--ib-fg-2', dark: '#A1A3AB', light: '#4B4D56', role: 'Secondary: labels, nav, descriptions that matter' },
      { token: '--ib-fg-3', dark: '#82858E', light: '#686B74', role: 'Tertiary: meta, helper, placeholders, axis ticks (>= 4.5:1 on every surface)' },
    ],
  },
  {
    title: 'Accent',
    rows: [
      { token: '--ib-iris', dark: '#8C9BFF', light: '#4F63D9', role: 'The one accent: focus ring, selection, active control value, single-series line' },
      { token: '--ib-iris-soft', dark: 'rgb(140 155 255 / 0.14)', light: 'rgb(79 99 217 / 0.10)', role: 'Selected row, text selection, field focus halo' },
      { token: '--ib-primary', dark: '#EDEEF0', light: '#18181B', role: 'Primary button fill (ink, not colour)' },
      { token: '--ib-primary-hover', dark: '#D2D3D6', light: '#323235', role: 'Primary button hover' },
      { token: '--ib-on-primary', dark: '#0B0C0E', light: '#FFFFFF', role: 'Text and icons on primary' },
    ],
  },
  {
    title: 'Semantic',
    rows: [
      { token: '--ib-good', dark: '#4CC38A', light: '#1F9D62', role: 'Ready, fits, copied: glyph fill' },
      { token: '--ib-good-fg', dark: '#4CC38A', light: '#167A4B', role: 'Good as text (>= 4.5:1)' },
      { token: '--ib-good-soft', dark: 'rgb(76 195 138 / 0.12)', light: 'rgb(31 157 98 / 0.10)', role: 'Rare tinted background behind a good notice' },
      { token: '--ib-warn', dark: '#E2AE4A', light: '#A87A0E', role: 'Caution glyph: tight fit, override, estimate unsure' },
      { token: '--ib-warn-fg', dark: '#E2AE4A', light: '#8A6200', role: 'Warn as text (>= 4.5:1)' },
      { token: '--ib-warn-soft', dark: 'rgb(226 174 74 / 0.12)', light: 'rgb(168 122 14 / 0.10)', role: 'Override badge background' },
      { token: '--ib-bad', dark: '#EB5757', light: '#D93F3F', role: 'Failed, does not fit, over capacity: glyph and segment fill' },
      { token: '--ib-bad-fg', dark: '#EB5757', light: '#C13030', role: 'Bad as text: blocking failure labels, field errors' },
      { token: '--ib-bad-soft', dark: 'rgb(235 87 87 / 0.12)', light: 'rgb(217 63 63 / 0.08)', role: 'Danger button hover, error field halo' },
      { token: '--ib-info', dark: '#8C9BFF', light: '#4F63D9', role: 'Info glyph; same hue as iris on purpose, not a fourth status hue' },
    ],
  },
  {
    title: 'Data series',
    rows: [
      { token: '--ib-series-1', dark: '#6F82F2', light: '#4F63D9', role: 'Periwinkle. Also model weights' },
      { token: '--ib-series-2', dark: '#BC7F35', light: '#C27A1E', role: 'Copper. Also context cache' },
      { token: '--ib-series-3', dark: '#1EA28F', light: '#0F9B89', role: 'Teal' },
      { token: '--ib-series-4', dark: '#A05FB2', light: '#7D4D8C', role: 'Orchid' },
      { token: '--ib-series-5', dark: '#8E9036', light: '#7F8026', role: 'Olive' },
    ],
  },
  {
    title: 'Memory',
    rows: [
      { token: '--ib-mem-weights', dark: '#6F82F2', light: '#4F63D9', role: 'Model weights (= series-1)' },
      { token: '--ib-mem-cache', dark: '#BC7F35', light: '#C27A1E', role: 'Context / KV cache (= series-2). Copper always means context' },
      { token: '--ib-mem-engine', dark: '#5A5D66', light: '#9C9EA6', role: 'Engine buffers, drafting overhead' },
      { token: '--ib-mem-other', dark: '#3A3C43', light: '#D4D5DA', role: 'Other apps' },
      { token: '--ib-mem-offload', dark: '#8A8D96', light: '#7D808A', role: 'Placement: weights in system RAM (fit bar)' },
      { token: '--ib-mem-free', dark: '#1C1D21', light: '#EEEEF1', role: 'Free capacity: the track' },
      { token: '--ib-mem-over', dark: '#EB5757', light: '#D93F3F', role: 'Over capacity / does not fit this engine' },
      { token: '--ib-mem-mark', dark: '#A1A3AB', light: '#4B4D56', role: 'Capacity tick (your GPU size)' },
    ],
  },
];
