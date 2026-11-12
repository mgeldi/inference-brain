// The words of the recipes (English, the shape its German twin must match): the tested
// suggestions of the Models screen, the recipe block of the model page, and the lines every
// surface that shows recipe values shares (where the values come from, what was adjusted to this
// PC, which build they need). `en.ts` mounts it as `recipes`.
//
// What the library writes about a recipe (its summary, the reason a build is needed) is data and is
// shown as it stands; everything around it is catalog text. A recipe's values are a measurement on
// one machine and are always called that: never "recommended settings" without the provenance.

export const recipes = {
  kind: {
    measured: 'Measured, not guaranteed',
    example: 'An example, not measured',
  },
  provenance: {
    label: 'Where these values come from',
    method: 'Method: {method}',
  },
  adjusted: {
    lead: 'Adjusted to this PC.',
    onCards: 'Measured on a {measured} card; this PC has a {here} card.',
    onMeasured: 'Measured on a {measured} card.',
    changes: 'Changed: {changes}.',
    memory: 'memory {from} → {to}',
    parallel: 'parallel requests {from} → {to}',
    system: 'part of the model in system memory',
    other: '{setting} {from} → {to}',
    nothing: 'Nothing had to change for this PC.',
    unknown: 'Not adjusted: the recipe or this PC does not say how large the graphics card is, so these are the values as measured.',
  },
  hardware: {
    cards: { one: 'one {memory} graphics card', other: '{count} graphics cards with {memory} each' },
    withMemory: '{cards} and {ram} of system memory',
  },
  needs: {
    build: 'Needs the {build} build',
    fallback: 'Upstream fallback available',
    noFallback: 'No upstream fallback',
  },
  setting: {
    context: 'Memory',
    gpu_layers: 'Placement',
    parallel: 'Parallel requests',
    batch: 'Batch size',
    threads: 'Threads',
    kv_cache: 'Memory-cache precision',
    reasoning_budget: 'Thinking budget',
    temperature: 'Temperature',
    top_p: 'Top-p',
    top_k: 'Top-k',
    min_p: 'Min-p',
    other: 'Setting {key}',
  },
  value: {
    all: 'All on the GPU',
    auto: 'Fitted automatically',
    layers: { one: '{count} layer on the GPU', other: '{count} layers on the GPU' },
    unset: 'Not set',
    tokens: '{count} tokens',
  },
  suggestions: {
    title: 'Suitable for this PC',
    lead: 'Tested suggestions',
    browse: 'Search all models',
    label: 'Tested suggestions for this PC',
    model: 'Model',
    format: 'Format',
    size: 'Size',
    fit: 'Fit',
    action: 'Action',
    sizeUnknown: 'Size not known',
    here: 'Already on this PC',
    notHere: 'Not on this PC',
    download: 'Download',
    downloadNamed: 'Download {model}',
    open: 'Open',
    openNamed: 'Open {model} and its recipe',
    loading: 'Loading the tested suggestions',
    none: 'No tested suggestions are available yet.',
    unavailable: 'This version cannot read the tested suggestions yet. “Add model” still searches and downloads.',
    failed: 'The tested suggestions could not be read.',
  },
  block: {
    title: 'Recipe',
    lead: 'Tested settings for this model',
    label: 'Recipe: {name}',
    setting: 'Setting',
    recipe: 'Recipe',
    now: 'Now',
    use: 'Use these settings',
    useBusy: 'Waiting for the estimate',
    staged: { one: '{count} setting is staged. Check the estimate, then apply with the button below.', other: '{count} settings are staged. Check the estimate, then apply with the button below.' },
    nothing: 'This model already has these settings. There is nothing to apply.',
    nothingStageable: 'None of these settings can be changed here, so there is nothing to apply.',
    status: {
      same: 'Already set',
      staged: 'Staged',
      rawWhich: 'Replaces the raw argument {arg}. The change is shown before it is saved.',
      locked: 'Locked by the engine',
      absent: 'This engine has no such setting',
      unmapped: 'Not a typed setting; use the raw arguments',
      build: 'Needs the {build} build',
    },
    upstream: {
      label: 'Use the upstream values instead',
      hint: 'They run on the standard build, but they were not measured. They differ from the measurement here:',
      differs: '{setting}: {recipe} instead of {measured}.',
      measured: 'Upstream value; measured: {measured}',
    },
    needsLead: 'Needs the {build} build.',
    lowered: 'Lowered from {was} for this PC',
    otherEngine: 'Measured on {measured}; this model runs on {engine}. The values do not carry over, so they are not applied here.',
    fallback: {
      none: 'This recipe needs a build that is not part of the standard engine, and it names no values for the standard build.',
      engines: 'Open Engines',
    },
  },
} as const;
