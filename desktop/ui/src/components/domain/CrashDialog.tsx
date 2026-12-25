// The crash dialog: what the window knows about a model that stopped on its own. One plain-language
// line when the lines name a cause this build knows, the lines the backend wrote in a block that
// scrolls, and the folder they sit in. It reads the lines when it opens (the shell's reader,
// `api.crash`) and is never silent: while they are coming it says so, and a refusal is words, never
// an empty dialog. Its own words are in `src/i18n/crashEn.ts`/`crashDe.ts`, so that the dialog stays
// a lazy chunk: the shell mounts it through the store, and `tools/audit-dist.mjs` keeps the initial
// JavaScript inside its budget.
import { FolderOpen } from 'lucide-react';
import { useEffect, useState } from 'react';

import { Button } from '../ui/Button';
import { Dialog, DialogContent, DialogFooter } from '../ui/Dialog';
import { Skeleton } from '../ui/Skeleton';
import { useI18n } from '../../i18n/react';
import { mapLeaves, pseudo, type Language } from '../../i18n';
import { crashDe } from '../../i18n/crashDe';
import { crashEn, type CrashWords } from '../../i18n/crashEn';
import type { CrashReader } from '../../app/crashGate';
import { tokenSize } from '../../lib/tokens';
import { crashCauseOf, type CrashCause } from './crashCause';

/** The crash words of a language; the pseudo-locale grows the English ones, as every screen does. */
export function crashWordsOf(language: Language): CrashWords {
  if (language === 'de') return crashDe;
  if (language === 'xx') return mapLeaves(crashEn, pseudo);
  return crashEn;
}

/** The dialog's name: the model it is about, in the words of the language. */
export function crashTitleOf(words: CrashWords, model: string | null): string {
  return model === null || model === '' ? words.titleNoModel : words.title.split('{model}').join(model);
}

/** How far the read of the crash folder got. */
type Read =
  | { readonly state: 'reading' }
  | { readonly state: 'lines'; readonly lines: readonly string[]; readonly cause: CrashCause | null }
  | { readonly state: 'refused' };

/** A smaller memory that should fit, for a start its engine refused for want of room. */
export interface CrashFix {
  readonly tokens: number;
  /** Saves the memory and starts the model: `null` when it starts, else the words of why not. */
  readonly start: () => Promise<string | null>;
}

/** The offer: what it does, its button, and why it did not work. */
function FixOffer({ fix, onStarted }: { readonly fix: CrashFix; readonly onStarted: () => void }) {
  const { language, format } = useI18n();
  const words = crashWordsOf(language).fix;
  const [state, setState] = useState<{ readonly busy: boolean; readonly error: string | null }>({ busy: false, error: null });
  const context = tokenSize(format, fix.tokens);
  const start = async (): Promise<void> => {
    setState({ busy: true, error: null });
    const error = await fix.start();
    setState({ busy: false, error });
    if (error === null) onStarted();
  };
  return (
    <div className="grid justify-items-start gap-2">
      <p className="m-0 max-w-[72ch] text-fg-2">{words.body.replace('{context}', context)}</p>
      <Button variant="primary" disabled={state.busy} onClick={() => void start()}>
        {words.start.replace('{context}', context)}
      </Button>
      {state.error === null ? null : (
        <p role="alert" className="m-0 text-bad-fg">
          {`${words.failed} ${state.error}`.trim()}
        </p>
      )}
    </div>
  );
}

interface ContentProps {
  /** Whether the lines are still coming. */
  readonly reading: boolean;
  readonly lines: readonly string[];
  readonly cause: CrashCause | null;
  /** Whether the shell refused to read the folder. Its reason stays in the logs: it is the shell's
   * English, not the window's language. */
  readonly refused: boolean;
  /** Opens the folder in the file manager, or `null` for a shell that cannot. */
  readonly openFolder: (() => void) | null;
  readonly fix?: CrashFix | null;
  readonly onClose: () => void;
}

/**
 * What is in the dialog below its name, in each of its states: the line of a known cause, the raw
 * lines in a block that scrolls and wraps (so nothing runs sideways at a shipped width), and the
 * footer's two actions. It draws the dialog's content and nothing around it, so the specimen and a
 * test can draw it as it stands.
 */
export function CrashContent({ reading, lines, cause, refused, openFolder, fix = null, onClose }: ContentProps) {
  const words = crashWordsOf(useI18n().language);
  return (
    <>
      <div className="grid gap-4 p-5">
        {reading ? (
          <div aria-busy="true" className="grid gap-2">
            <p className="m-0 text-fg-2">{words.reading}</p>
            <div className="grid gap-1.5 rounded-lg border border-line bg-field px-3 py-2.5">
              <Skeleton className="h-3 w-[85%]" />
              <Skeleton className="h-3 w-full" />
              <Skeleton className="h-3 w-[70%]" />
              <Skeleton className="h-3 w-[90%]" />
            </div>
          </div>
        ) : refused ? (
          <p role="alert" className="m-0 text-fg-2">
            {words.refused}
          </p>
        ) : (
          <>
            {cause === null ? null : <p className="m-0 max-w-[72ch] text-fg-2">{words.cause[cause]}</p>}
            {fix === null ? null : <FixOffer fix={fix} onStarted={onClose} />}
            <div className="grid gap-1.5">
              <span className="text-xs font-medium text-fg-2">{words.lines}</span>
              <pre
                role="log"
                aria-live="off"
                aria-label={words.lines}
                // A scrolling region must be reachable by keyboard (WCAG 2.1.1); the lines are one.
                // eslint-disable-next-line jsx-a11y/no-noninteractive-tabindex
                tabIndex={0}
                className="m-0 max-h-[320px] overflow-y-auto overflow-x-hidden rounded-lg border border-line bg-field px-3 py-2.5 font-mono text-code leading-[22px] whitespace-pre-wrap break-words text-fg-2 [overflow-wrap:anywhere] focus-visible:outline-offset-[-2px]"
              >
                {lines.length === 0 ? words.noLines : lines.join('\n')}
              </pre>
            </div>
          </>
        )}
      </div>
      <DialogFooter>
        {openFolder === null ? null : (
          <Button variant={fix === null ? 'primary' : 'ghost'} className="ml-auto" icon={FolderOpen} onClick={openFolder}>
            {words.openFolder}
          </Button>
        )}
        <Button variant="ghost" className={openFolder === null ? 'ml-auto' : undefined} onClick={onClose}>
          {words.close}
        </Button>
      </DialogFooter>
    </>
  );
}

interface CrashDialogProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** The crash folder to read. */
  readonly path: string;
  /** The model the crash is about, by its shown name, or `null` when the window cannot say. */
  readonly model: string | null;
  /** The shell's reader of crash folders, or `null` for a shell that cannot read one. */
  readonly reader: CrashReader | null;
  /** Opens a crash folder in the file manager, or `null` for a shell that cannot. */
  readonly openFolder: ((path: string) => Promise<void>) | null;
  readonly fix: CrashFix | null;
}

/**
 * The dialog itself: the window's one crash dialog, opened through the store by the toast of a model
 * stopped outside, by the start page's failed state and by Activity's crash rows. The lines are read
 * when it opens; closing it closes the window's state, and Esc and the scrim close it the same way.
 */
export function CrashDialog({ open, onOpenChange, path, model, reader, openFolder, fix }: CrashDialogProps) {
  const words = crashWordsOf(useI18n().language);
  const [read, setRead] = useState<Read>({ state: 'reading' });

  useEffect(() => {
    if (!open) return undefined;
    if (reader === null) {
      setRead({ state: 'refused' });
      return undefined;
    }
    let gone = false;
    setRead({ state: 'reading' });
    reader.summary(path).then(
      (summary) => {
        if (gone) return;
        setRead({ state: 'lines', lines: summary.lines, cause: crashCauseOf(summary.lines) });
      },
      () => {
        if (!gone) setRead({ state: 'refused' });
      },
    );
    return () => {
      gone = true;
    };
  }, [open, path, reader]);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        title={crashTitleOf(words, model)}
        closeLabel={words.close}
      >
        <CrashContent
          reading={read.state === 'reading'}
          lines={read.state === 'lines' ? read.lines : []}
          cause={read.state === 'lines' ? read.cause : null}
          refused={read.state === 'refused'}
          openFolder={openFolder === null ? null : () => void openFolder(path)}
          fix={fix}
          onClose={() => {
            onOpenChange(false);
          }}
        />
      </DialogContent>
    </Dialog>
  );
}
