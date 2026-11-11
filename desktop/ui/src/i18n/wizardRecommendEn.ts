// The words of the recommendation step (English, the shape its German twin must match): the model and
// engine pair this PC suits, each with its role, its facts and the sentence that says why the first one
// is first. `wizardEn.ts` mounts it as `wizard.recommend`. The facts, the speeds and the order are the
// library's (`pairs` of the product snapshot); every number in a sentence is a `{placeholder}` that
// `pairWords.ts` fills through the formatters. A speed is "estimated" unless a measurement on the same
// hardware says otherwise, and the sentence says which.

export const recommend = {
  title: 'Recommended for this PC',
  lead: 'A model and an engine that suit this PC. One button sets up both and starts the model.',
  purpose: {
    label: 'Mostly for',
    general: 'Everyday use',
    coding: 'Coding',
  },
  byEngine: { title: 'Other engines', group: 'Models for {engine}' },
  group: 'Recommended models',
  role: {
    recommended: 'Recommended',
    balanced: 'Balanced',
    better_answers: 'Better answers',
    faster: 'Faster',
    longer_memory: 'Longer memory',
    smaller_download: 'Smaller download',
    also_good: 'Also a good fit',
    manual_setup: 'Set up by hand',
  },
  fact: {
    answers: 'Answers',
    speed: 'Answer speed',
    basis: 'Basis',
    memory: 'Memory (context)',
    runsOn: 'Runs on',
    download: 'Download',
    engine: 'Engine',
    licence: 'Licence',
    why: 'Why',
  },
  licence: { other: 'The provider’s own licence' },
  ground: {
    measured: 'Measured on the same hardware',
    curated: 'Maintainer’s recommendation',
    estimated: 'Estimated',
  },
  quality: {
    basic: 'Basic',
    good: 'Good',
    strong: 'Strong',
    very_strong: 'Very strong',
  },
  speed: {
    fast: 'Fast · estimated',
    smooth: 'Smooth · estimated',
    slow: 'Slow · estimated',
    fastShort: 'Fast',
    smoothShort: 'Smooth',
    slowShort: 'Slow',
    measured: '{rate} tokens/s · measured on {machine}',
    measuredOtherBuild: '{rate} tokens/s · measured on {machine}, build {build}',
    measuredShort: '{rate} tokens/s · comparison measurement',
    measuredShortOtherBuild: '{rate} tokens/s · comparison measurement with build {build}',
    machineUnknown: 'a similar PC',
  },
  runsOn: {
    card: 'Graphics card · {used} of {card}',
    experts: 'Graphics card and system memory · {card} + {ram}',
    processor: 'Processor · {used} of {ram} system memory',
  },
  memory: {
    tokens: '{tokens} tokens',
    lowered: '{tokens} tokens · lowered from {from} to fit',
  },
  download: {
    size: '{size} · about {time} at {mbit} Mbit/s',
    here: 'None · the model is on this PC',
  },
  engineRoute: {
    automatic: '{engine} · installs by itself',
    installed: '{engine} {version} · installed',
    installedNoVersion: '{engine} · installed',
    cpuBuild: 'Uses the processor: {why}',
  },
  caution: {
    commitTight:
      'This model needs about {needs} GB of Windows memory reservation (commit), and {free} GB are free right now. That is too tight. Windows can enlarge the page file by itself, and then it starts anyway but leaves almost no reserve for other programs. Otherwise starting it can fail or make other programs crash.',
    help: 'What helps: close other programs, or enlarge the Windows page file. If a smaller variant is listed, it is the safer choice.',
  },
  compact: '{quality} · {speed} · {memory} · {size}',
  why: {
    best_balance: 'The best answers at a comfortable speed that fit this PC.',
    best_but_slow: 'The best answers that fit this PC; on this PC they come slowly.',
    only_fit: 'The only model on the list that fits this PC.',
  },
  basis: {
    estimated: 'Speeds are estimated: none was measured on the same hardware yet. The order weighs answer quality, speed and memory.',
    measured: 'Where a speed was measured on the same hardware, the measurement counts instead of the estimate.',
  },
  judged: {
    noCard:
      'No graphics card found: models run on the processor, so the list holds smaller models. A graphics unit built into the processor is not counted; on Windows only NVIDIA cards are recognised so far.',
    cardMemoryUnknown: 'The graphics card’s memory could not be read, so the list is judged as if models ran on the processor.',
    largestCard: 'Judged on the largest graphics card.',
  },
  leftOut: {
    tooBig: {
      one: '{count} model of the list needs more memory than this PC has.',
      other: '{count} models of the list need more memory than this PC has.',
    },
    diskShort: {
      one: '{count} model needs more free disk space than the {free} there are.',
      other: '{count} models need more free disk space than the {free} there are.',
    },
    tooSlow: {
      one: '{count} model would answer too slowly here.',
      other: '{count} models would answer too slowly here.',
    },
    engineUnavailable: {
      one: '{count} model needs an engine this PC cannot run.',
      other: '{count} models need an engine this PC cannot run.',
    },
  },
  manual: {
    title: 'Also possible, set up by hand',
    needs_prepared_model: '{engine} needs the model prepared for it first; Inference Brain cannot do that by itself yet. “Choose manually” leads there.',
    engine_guided: '{engine} is set up by hand on this PC; the Engines screen walks through it. “Choose manually” leads there.',
    engine_adopt: '{engine} is used where it is already installed. “Choose manually” leads there.',
  },
  nothing: {
    title: 'No model on the list fits this PC',
    tooSmallCard: 'The smallest, {model}, needs about {needs} of graphics card memory; this PC has {have} for models.',
    tooSmallSystem: 'The smallest, {model}, needs about {needs} of system memory; this PC has {have} for models.',
    diskShort: 'Not enough free disk space: {model} needs {needed}, {free} are free.',
    memoryUnread: 'The memory of this PC could not be read.',
    noCandidates: 'This build has no recommendation for this purpose.',
    next: '“Choose manually” adds a model file of your own or searches Hugging Face.',
  },
  setUp: 'Set up and start',
  chooseManually: 'Choose manually',
  unavailable: 'Setting up by itself is not available in this build yet.',
  reason: {
    byHand: 'This pair is set up by hand; “Choose manually” leads there.',
    placeUnknown: 'This build cannot tell where this pair runs, so it cannot set it up by itself.',
  },
  // --- the one-button setup: progress, failure, cancel, done (T-09Z3 c) ---
  progress: {
    title: 'Setting up {model}',
    lead: 'The engine, then the model, then the start. Closing the window does not stop it.',
    group: 'Progress of the setup',
    part: {
      engine: 'Engine',
      model: 'Model',
      start: 'Start',
    },
    waitEngine: 'Waits for the engine',
    waitModel: 'Waits for the model',
    downloading: 'Downloading · {done} of {total} · {percent}',
    checking: 'Checking the files',
    installing: 'Installing',
    testing: 'Testing the engine',
    adding: 'Adding the model',
    starting: 'Starting',
    engineDone: '{engine} {version} · installed',
    engineDoneNoVersion: '{engine} · installed',
    engineHere: '{engine} {version} · already installed',
    engineHereNoVersion: '{engine} · already installed',
    modelDone: 'Downloaded and added',
    modelHere: 'Already on this PC',
    modelFound: 'Found in the models folder and added',
    startDone: 'Start requested',
    anotherModel: 'Not started: another model is running',
    notStarted: 'Not started',
    cancelled: 'Cancelled',
    working: 'Working',
  },
  fail: {
    install: 'The engine could not be installed. Details are in the logs.',
    download: 'The model could not be downloaded. Details are in the logs.',
    add_row: 'The model was downloaded but could not be added. Details are in the logs.',
    add_found: 'The model file was found in the models folder but could not be added. Details are in the logs.',
    old_catalog: 'The catalog is in an older format, which cannot say where this model runs. Nothing was downloaded. Updating the catalog with “ib migrate” fixes this, or “Choose manually” adds a model the usual way.',
    other_file_there: 'Another file of that name is in the models folder. Details are in the logs.',
    prepare: 'The model could not be prepared for the engine. Details are in the logs. Try again continues with the steps that are not done yet.',
    start: 'The model could not be started. Details are in the logs.',
    memory_check: 'The memory check stopped the start. A smaller memory (context) helps.',
    unknown: 'An error occurred. Details are in the logs.',
  },
  failed: {
    title: '{model} is not set up yet',
    lead: 'What is done stays done. Try again continues where it stopped.',
  },
  cancelled: {
    title: 'Setup cancelled',
  },
  cancelNote: 'Cancelling deletes the part of the model downloaded so far.',
  cancel: 'Cancel setup',
  settingUp: 'Setting up',
  tryAgain: 'Try again',
  lowerMemory: 'Lower the memory',
  continue: 'Continue',
  confirm: {
    title: 'Cancel the setup?',
    body: 'The part of the model downloaded so far ({size}) is deleted. The engine stays installed.',
    keep: 'Keep setting up',
  },
  done: {
    title: '{model} is set up',
    anotherModel: 'Another model is running, so it was not started. Models starts it.',
  },
} as const;
