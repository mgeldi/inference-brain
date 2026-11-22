// The words of the memory preflight modal (English, the shape its German twin must match). A start
// the daemon's memory check refuses opens it; the mockup (`home-preflight`) is the reference. The
// daemon's own sentence is never shown here, only what the window works out from its figures; the
// warning of a start that went ahead is the one place the sentence itself is the copy.

export const preflight = {
  title: {
    /** The model needs more than what is free for it now. */
    now: '{model} does not quite fit right now',
    /** The model needs more than the card and the system memory hold together. */
    machine: '{model} does not fit this PC',
    anyway: 'Start {model} anyway?',
  },
  body: {
    /** The check measured an estimate against what is free. */
    estimate: 'The memory check before the start measured: {model} needs about {need} of GPU memory. {free} are free for it.',
    /** The check measured the weights alone. */
    weights: 'The memory check before the start measured: the weights of {model} alone are {need}. {free} of GPU memory are free for it.',
    /** The check could not read what is free. */
    unknownFree: 'The memory check before the start measured: {model} needs about {need} of GPU memory.',
    /** The check says the machine as a whole is too small. */
    machine: 'The memory check measured: the weights of {model} alone are {need}. The card holds {card} and the system memory {ram}, {total} together.',
    /** The check read neither figure. */
    nothing: 'The memory check before the start found that {model} will not fit.',
    kept: 'Nothing was stopped: the model that runs now keeps running.',
    anyway:
      'The memory check says it does not fit. {model} may stop with “out of memory”, or other apps may lose the card. No setting is changed.',
  },
  rail: {
    pool: 'GPU · {size}',
    short: 'too little',
    other: 'Other apps',
    rest: 'Memory and engine',
    over: 'Missing',
    summary: 'Other apps {other}, {model} {need}, of which {over} are over the limit',
    summaryFits: 'Other apps {other}, {model} {need}',
    summaryUnknown: 'The size of the card is not known',
    unknown: 'The size of the card is not known, so the memory cannot be drawn.',
  },
  ways: {
    label: 'How should it start?',
    checking: 'Checking what fits',
    checkingBody: 'Working out which way out works on this PC.',
    less: {
      title: 'Start with {context} instead of {current} memory',
      titleLocked: 'Start with less memory',
      aside: 'Fits · {free} free',
      body: '{model} forgets sooner; nothing else changes. It can be raised again later.',
    },
    system: {
      title: 'Move part of the model to system memory',
      aside: 'Slower',
      body: 'The engine places what does not fit on the card in system memory. It answers more slowly; how much slower depends on the model.',
    },
    hook: {
      title: 'Ask {apps} to free memory first',
      titleLocked: 'Ask the app holding the GPU to free memory first',
      aside: 'Waits up to {wait}',
      body: 'Calls the hook again. If the app does not let go, the model that runs now stays loaded.',
    },
    why: {
      raw: 'The memory is set by the raw argument {arg}. Change it on the model’s page.',
      absent: 'This engine has no such setting.',
      noneFits: 'Not even the smallest memory fits what is free now.',
      noneFitsSystem: 'Even with the rest in system memory it would not fit.',
      lift: 'This would rewrite the model’s raw arguments. Change it on the model’s page, where the change to the command is shown.',
      noContext: 'The memory this model starts with is not known.',
      tooBig: 'The weights alone are more than the card and the system memory hold together ({total}).',
      already: 'This model already lets the engine place the rest in system memory.',
      notInCatalog: 'This model is not in the catalog, so its settings cannot be saved here.',
      preview: 'The memory check could not preview this model: {words}',
      previewNone: 'The memory check could not preview this model.',
      noHook: 'No hook is set up. Add one in Settings, under Hooks before start.',
      hooksSkip: 'Every hook that is set up skips this model.',
    },
  },
  footer: {
    measured: 'Measured {time}',
    cancel: 'Cancel',
    anyway: 'Start anyway',
    anywayHint: 'May stop with “out of memory” or push other apps off the card',
    startLess: 'Start with {context}',
    startSystem: 'Move part and start',
    startHook: 'Ask and start',
    start: 'Start',
    back: 'Back',
    confirmAnyway: 'Yes, start anyway',
  },
  busy: {
    saving: 'Saving the setting',
    starting: 'Starting',
  },
  error: {
    fallbackRunning: 'The fallback model {model} is running.',
    save: 'The setting could not be saved: {words}',
    saveNone: 'The setting could not be saved.',
    start: 'The start failed: {words}',
    startNone: 'The start failed.',
  },
  /** The warning of a start that went ahead: the daemon's own sentence, marked as its words (PL1:
   * a sentence another program writes is shown as it stands, never reworded). */
  warning: 'The memory check says: {sentence}',
  warningMeasured: '{sentence}',
} as const;
