// The crash dialog's words, in English. The dialog is a lazy chunk the window loads when a person
// asks why a model stopped, and its sentences sit beside it: the initial JavaScript is measured by
// `tools/audit-dist.mjs`, so the words of a dialog that is rarely opened do not ride in the catalog
// every screen loads. `de` has the same keys and the same placeholders
// (src/components/domain/__tests__/crashCopy.test.ts says so), and the rules of
// docs/development/copy.md hold here: an error says what happened and the one next step, a button
// names its action, a status line addresses nobody.

/** The words of the crash dialog, in the language of the window. */
export interface CrashWords {
  /** The dialog's name: which model crashed. */
  readonly title: string;
  /** Its name when the window cannot say which model the crash is about. */
  readonly titleNoModel: string;
  /** Said while the lines are being read. */
  readonly reading: string;
  /** Said when the folder cannot be read; the shell's reason is not shown (it is not in the window's language). */
  readonly refused: string;
  /** The name of the block of lines: its heading, and its name for assistive technology. */
  readonly lines: string;
  /** What the block says when the model wrote no line of trouble before it stopped. */
  readonly noLines: string;
  /** The footer's one action: the folder in the file manager. */
  readonly openFolder: string;
  /** The footer's close. */
  readonly close: string;
  /** One plain-language line, said when the lines name a cause this build knows. */
  readonly cause: {
    readonly mtp: string;
    readonly oom: string;
    readonly architecture: string;
  };
  /** The smaller memory offered after a start the engine refused for want of room. */
  readonly fix: { readonly body: string; readonly start: string; readonly failed: string };
}

export const crashEn: CrashWords = {
  title: 'The crash of {model}',
  titleNoModel: 'The crash of the model',
  reading: 'Reading the crash folder…',
  refused: 'The crash folder could not be read. Details are in the logs.',
  lines: 'The last lines the model wrote',
  noLines: 'The model wrote no error before it stopped. The logs have everything it wrote.',
  openFolder: 'Open the crash folder',
  close: 'Close',
  cause: {
    mtp: 'The settings ask for look-ahead (MTP), but this model file has no MTP head. Choose a preset without it.',
    oom: 'The card ran out of memory. Lower the memory (context) or choose a smaller preset.',
    architecture: 'This llama.cpp build cannot read this model file. A newer build may.',
  },
  fix: {
    body: 'A memory of {context} should fit into what was free. It is saved for this model.',
    start: 'Start with {context}',
    failed: 'The model was not started.',
  },
};
