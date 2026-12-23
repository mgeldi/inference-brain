// The words of the Hugging Face search and download (English, the shape its German twin must
// match). A separate file only so that the panel's words stay in one place; `en.ts` mounts it as
// `hf`. The panel is the same in "Add a model" (Models) and in the model step of the setup wizard.
// The sentences of the library (why a quant was chosen, what the hub answered) are not here: they
// are the library's own words and are shown as they stand.

export const hf = {
  tab: {
    label: 'Where the model comes from',
    pc: 'On this PC',
    hub: 'Hugging Face',
  },
  panel: { label: 'Hugging Face' },
  notice: {
    lead: 'This contacts huggingface.co.',
    body: 'When you search, select a released model or start a download. It sends your search words, the file you pick and, if saved, your token.',
  },
  search: {
    releases: 'Models by engine release',
    needRelease: 'To add this model, install or update {engine} under Engines.',
    label: 'Search Hugging Face',
    hint: 'Search by model name or enter an owner/repository.',
    placeholder: 'Name of a model or an author',
    submit: 'Search',
    cancel: 'Cancel search',
    needQuery: 'Enter a word to search for.',
  },
  token: {
    toggle: 'Hugging Face token (optional)',
    label: 'Token',
    hint: 'Only models that ask for it (gated ones) need one. It goes straight to the system keyring and is not shown again. To remove it, use Settings, Credentials.',
    placeholder: 'Paste a token',
    save: 'Save token',
    saved: 'Saved in the system keyring. It is not shown again.',
    empty: 'Paste the token first.',
    failed: 'The token was not saved: {words}',
    failedNone: 'The token was not saved. Details are in the logs.',
  },
  searching: 'Searching Hugging Face',
  addExistingFile: 'Add existing file',
  catalogUnavailable: 'The catalog file is unavailable: {file}',
  cancelled: 'The search was cancelled.',
  idle: {
    title: 'Nothing searched yet',
    body: 'Results appear here, each with the version that fits this PC.',
  },
  none: {
    title: 'Nothing found for “{query}”',
    body: 'Try fewer or other words.',
  },
  failed: {
    none: 'The search failed. Details are in the logs.',
    words: 'The search failed: {words}',
    retry: 'Try again',
  },
  results: {
    label: 'Search results',
    count: {
      one: '{count} repository for “{query}”, most downloaded first',
      other: '{count} repositories for “{query}”, most downloaded first',
    },
  },
  legend: { scale: 'All bars on one scale, 0 to {max} GB' },
  count: {
    download: '{shown} download',
    downloads: '{shown} downloads',
    like: '{shown} like',
    likes: '{shown} likes',
  },
  fit: {
    gpu: 'File fits the graphics card',
    system: 'File larger than the graphics card',
    check: 'Only the file’s size against the memory of the graphics card. Once the model is added, the Models screen judges it with its context and with what runs now.',
    none: 'Too big for this PC',
    unknown: 'Fit not known',
    unread: 'Files could not be read',
    unsupported: 'Not a chat model · not supported',
    folderYes: 'Folder fits this PC',
    folderCheck: 'The memory the setup entry states for this folder, set against the graphics card and the system memory of this PC. It is the check the setup uses to offer the entry.',
    folderLikely: 'Likely fits this PC',
    folderUnlikely: 'Likely does not fit this PC',
    folderEstimated: 'Worked out from the folder’s file sizes by the rule of the memory check at the start, with the engine’s own memory as measured for the shipped model (context 131,072 tokens). Not measured on this PC.',
  },
  // A repository that is one released model folder (Edge0’s), not a set of quants: it has no file to
  // pick, so the list says what it is and what it weighs, and the open page says what its one button does
  // (downloads the folder, checks every file, sets up the engine, adds the model and starts it), what
  // stops it, and how a run that did not go through ended.
  folder: {
    tag: '{engine} folder',
    title: 'Model folder',
    size: { one: '{size} in {count} file', other: '{size} in {count} files' },
    source: 'From huggingface.co/{repo}.',
    here: '{size} of it is already in the models folder and is not downloaded again.',
    checked: 'Every file is checked against what Hugging Face states for it (commit {commit}).',
    engineHere: '{engine} is installed.',
    // Where the engine is not installed: said by how its install plan gets it here (a build of pinned source, a download, or not known yet).
    engineBuild: '{engine} is not installed yet and is set up first (on Linux it is built from source, a few minutes).',
    engineDownload: '{engine} is not installed yet and is set up first ({size} to download).',
    engineMissing: '{engine} is not installed yet and is set up first.',
    what: 'Downloads the {files} files of the folder into your models folder, checks each one, sets up the {engine} engine if it is missing, adds the model and starts it.',
    button: 'Download and set up ({size})',
    buttonHere: 'Set up',
    plan: 'Reading the folder’s file list …',
    // What stops the button, in the words of the page; the ones of the plan (a refusal after the press) are `refused`.
    block: {
      noCommit: 'Hugging Face names no commit for this repository, so its files cannot be checked.',
      incomplete: 'The folder lacks {file}, which {engine} needs.',
      unknown: 'This folder cannot be set up from here.',
      unsupported: '{engine} does not run on this PC, so this folder cannot be set up here.',
      busy: 'Another setup is running. This one can start when it has finished.',
      unavailable: 'This version of the app cannot set up a model folder.',
    },
    refused: {
      title: 'The folder was not set up',
      revisionMoved: 'The repository changed on Hugging Face since it was listed. Search again, then start the download.',
      modelUnknown: '{engine} as this app sets it up does not run this model ({name}). Nothing was downloaded.',
      unverifiable: '{file} cannot be checked: Hugging Face publishes no SHA-256 for it. Nothing was downloaded.',
      mismatch: '{file} did not arrive as Hugging Face lists it. Nothing was written. A damaged download or a file that changed on Hugging Face can cause this; try again later.',
      unsafeName: '{name} cannot be written: its name is not one this app can write as a file, or another file of the folder has the same name in other letters. Nothing was downloaded.',
      pathTooLong: 'A file of the folder would have a path of {chars} characters, and Windows opens at most {limit}. Put the models folder higher in the filesystem, then start again. Nothing was downloaded.',
      noRoom: 'Not enough disk space: {need} still to download, {free} free.',
    },
    notStarted: { title: 'The model was added but not started' },
    run: {
      cancelNote: 'Cancelling deletes the file that is being downloaded. Files that are whole stay in the models folder, and a new start continues from them.',
    },
    // What a cancel left, by where the setup stood: nothing was fetched yet (the plan), the engine step, a file in transfer (only that one is deleted), or any other moment of the model.
    cancelled: {
      title: 'Setup cancelled',
      plan: 'Nothing was downloaded.',
      engine: 'The engine step was stopped before any model file was downloaded.',
      body: 'The file that was being downloaded was deleted. Files that are whole stay in the models folder, and a new start continues from them.',
      model: 'Files that are whole stay in the models folder, and a new start continues from them.',
    },
  },
  bar: {
    none: 'No version to compare',
    chosen: '{quant} ({size}) is chosen for this PC',
    smallest: 'The smallest version, {quant} ({size}), does not fit this PC',
    spill: 'The smallest version, {quant} ({size}), is larger than the graphics card; system memory takes the rest',
  },
  row: { note: 'Its files could not be read: {words}' },
  licence: {
    title: 'Licence',
    none: 'No licence',
    tip: 'The licence the author states on the model page',
    tipNamed: 'The licence the author states on the model page: {licence}',
    missing:
      'The model page records no licence, so this app will not download it. Ask the author to state one, or choose another model.',
    body: 'This is the licence the author states on the model page. It says what you may do with the model; read it there before you use it.',
  },
  gated: {
    tag: 'Gated',
    tip: 'The author asks for an approved Hugging Face account',
    body: 'This model is gated: Hugging Face serves it only to an account the author approved. Save a token of that account, then download.',
    addToken: 'Add a token',
  },
  detail: { back: 'Back to results' },
  files: {
    title: 'Version (quant)',
    label: 'Versions of this model',
    none: 'This repository has no complete model file to download.',
    chosen: 'Chosen by file size',
    fitsNow: 'Smaller option for currently free VRAM',
    here: 'Already on this PC',
    parts: { one: '{size} in {count} part', other: '{size} in {count} parts' },
    aside: {
      one: '{count} other listed file is not a complete model (a part of an incomplete set, a projector or an importance matrix) and is left out.',
      other: '{count} other listed files are not complete models (parts of incomplete sets, projectors or importance matrices) and are left out.',
    },
  },
  reason: {
    title: 'Why this one',
    none: 'Why none is chosen',
    capacity: '{device} has {total} in total. The check keeps {reserve} free for the engine and its cache.',
    systemMemory: 'System memory',
    free: '{size} of VRAM is currently free.',
    estimated: 'This compares file sizes only: the file is smaller than that memory. Whether the model runs well is the engine’s and the settings’ question.',
    noFit: 'This compares file sizes only: no version’s file is smaller than that memory. A launch that keeps part of the model in system memory can still run a larger one, slower.',
  },
  large: {
    warning: 'This version’s file is larger than the memory it is compared with above. It runs only with part of it in system memory, slower, or not at all.',
    confirm: 'Download it anyway',
  },
  block: {
    noEngine: 'No engine is set up yet, so a downloaded file could not be added. Set one up first under Engines.',
    noLicence: 'No licence is recorded on the model page, so it is not downloaded.',
    changedBuild: 'The publisher has changed the model files. Compatibility for this revision still needs verification.',
    noChecksum: 'Hugging Face publishes no checksum for this file, so it could not be checked and is not downloaded.',
    strataQwen4Pack: 'Choose Qwen4 in the Strata engine catalog to download the pack together with its lookup table, tokenizer and draft layer.',
    strataInklingFile: 'This Strata component reads the released Inkling 2 Mini SQ-10, SQ-15, SQv2-20, GSQ-RCO IQ3_S and Unsloth UD-Q4_K_XL files.',
    strataOther: 'Strata supports Qwen4-35B-A3B, Muse 1.5 Glimmer, Inkling 2 Mini and Qwen3.8 Flash Next models; Hugging Face says this is another model ({architecture}). It is not downloaded: with llama.cpp as the engine it can be loaded.',
    strataOwnPath: 'Strata runs Qwen3.6-35B-A3B ({architecture}) only through its own setup, which Inference Brain does not offer yet. It is not downloaded: with llama.cpp as the engine it can be loaded.',
  },
  download: {
    what: 'Contacts huggingface.co. Added once the checksum matches.',
    basaltVersion: 'Listed as compatible with Basalt {version} or later.',
    matchedBuild: 'All published weight checksums match the community build reviewed for this engine.',
    strataInklingSetup: 'First use with managed Strata also downloads the Inkling text engine (444–663 MB) and tokenizer data (26 MB).',
    strataUnknown: 'Hugging Face states no architecture for this model. Whether Strata runs it shows only once the file is here; if not, it is not added and can be used with llama.cpp.',
    button: 'Download',
    buttonSize: 'Download {size}',
    chooseFirst: 'Choose a version first.',
    notStarted: 'The download did not start: {words}',
    notStartedNone: 'The download did not start. Details are in the logs.',
  },
  run: {
    label: 'Download progress',
    amount: '{done} of {total}',
    cancel: 'Cancel download',
    cancelling: 'Cancelling',
    starting: 'Starting the download',
    unreadable: 'The download ended, but its result could not be read. Look in your models folder.',
    stage: {
      starting: 'Starting',
      downloading: 'Downloading',
      verifying: 'Checking the file',
      publishing: 'Writing to the models folder',
    },
    hint: {
      starting: 'Asking Hugging Face for the file list and checking the licence and the free disk space.',
      downloading: 'The download goes on if this panel is closed. Cancelling deletes the partial file.',
      verifying: 'Reading the whole file once and comparing it with the SHA-256 that Hugging Face publishes. A large file takes a minute.',
      publishing: 'The checksum matched. Moving the file into place.',
    },
  },
  done: {
    title: 'Downloaded and checked',
    checked: 'The file matches the checksum Hugging Face publishes ({digest}…). {size}, in your models folder:',
    close: 'Done',
    another: 'Back to results',
    visionOn: 'Reads images: the picture reader was fetched with it.',
    visionOff: 'Images are off: the picture reader does not fit easily. “Understand images” on the model’s page switches them on.',
    visionFailed: 'The picture reader could not be fetched. The model works without it; “Understand images” on its page tries again.',
  },
  add: {
    adding: 'Adding it to your models',
    done: '{name} is added to your models.',
    failed: 'The file is in your models folder, but it was not added to your models: {words}',
    failedNone: 'The file is in your models folder, but it was not added to your models. Details are in the logs.',
    retry: 'Add it again',
  },
  // A download that ends while no panel follows it, with the file in the models folder and no row
  // for it: told once as a notification, by the core (`Notice::DownloadNotAdded`). The library's
  // words can hold the catalog's path, so they stay in the panel and the job's log.
  unadded: {
    title: 'A downloaded model was not added',
    body: '{file} is in your models folder, but not on your model list. To add it, use “Add model”, then “On this PC”.',
  },
  end: {
    cancelled: {
      title: 'Download cancelled',
      body: 'The partial file was deleted. Nothing was written to your models folder.',
    },
    checksum: {
      title: 'The checksum did not match',
      body: 'The file was deleted. Nothing was written to your models folder. A damaged download or a file that changed on Hugging Face can cause this; try again later.',
    },
    placing: {
      title: 'The file is checked but could not be placed',
      body: 'Its checksum matched. It was not moved into your models folder; the details say where it is kept.',
    },
    transfer: {
      title: 'The download stopped',
      body: 'The file is not in your models folder. A partial file may be kept so that a new download continues where this one stopped.',
    },
    refused: {
      title: 'The download did not start',
      body: 'Nothing was downloaded.',
    },
    here: {
      title: 'This file is already in your models folder',
      body: 'Nothing was downloaded and nothing was overwritten. The file can be added to your models as it is.',
      add: 'Add this file',
    },
    words: 'Details: {words}',
    back: 'Back',
  },
  wizard: {
    title: 'Get a model from Hugging Face',
    body: 'Search for a model, see which version fits this PC and download it with its checksum verified. This contacts huggingface.co.',
    open: 'Search Hugging Face',
    close: 'Close the search',
    get: 'Find on Hugging Face',
    getNamed: 'Find on Hugging Face: {model}',
    noEngine: 'Set up an engine first.',
  },
} as const;
