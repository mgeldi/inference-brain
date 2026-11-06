// The words of the model picker (English, the shape its German twin must match). The picker is one
// component used by Roles, the start page and Settings, so its words are one group, mounted by
// `en.ts` as `modelPicker`. The words of a row (its name, quant and engine) are data, not copy.

export const modelPicker = {
  placeholder: 'Search by name, quant, memory (context) or engine',
  list: 'Models',
  readyToStart: 'Ready to start',
  readyHeading: 'Ready to start',
  notReadyHeading: 'Not ready',
  showNotReady: 'Show models that are not ready ({count})',
  noMatch: 'No model matches “{query}”.',
  noMatchReady: 'No model that is ready matches “{query}”.',
  noneReady: 'No model is ready to start on this PC.',
  results: { one: '{count} model listed', other: '{count} models listed' },
  clear: 'Clear search',
  loaded: 'Loaded',
  why: {
    file: 'File missing',
    engine: 'Engine missing',
    fit: 'Does not fit',
    download: 'Downloading',
    remote: 'Runs elsewhere',
    archived: 'Archived',
  },
} as const;
