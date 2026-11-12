// The crash dialog: what the window knows about a model that stopped on its own. One plain-language
// line when the lines name a cause this build knows, the lines the backend wrote in a block that
// scrolls, and the folder they sit in. It reads the lines when it opens (the shell's reader,
// `api.crash`) and is never silent: while they are coming it says so, and a refusal is words, never
// an empty dialog. Its own words are in `src/i18n/crashEn.ts`/`crashDe.ts`, so that the dialog stays
// a lazy chunk: the shell mounts it through the store, and `tools/audit-dist.mjs` keeps the initial
// JavaScript inside its budget.
import { FolderOpen } from 'lucide-react';
import { useEffect, useState } from 'react';

import { IbError } from '../../api';
import { Button } from '../ui/Button';
import { Dialog, DialogContent, DialogFooter } from '../ui/Dialog';
import { Skeleton } from '../ui/Skeleton';
import { useI18n } from '../../i18n/react';
import { mapLeaves, pseudo, type Language } from '../../i18n';
import { crashDe } from '../../i18n/crashDe';
import { crashEn, type CrashWords } from '../../i18n/crashEn';
import type { CrashReader } from '../../app/crashGate';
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

/** The words a refusal carries (an `IbError` has them), and nothing for a failure that has none to show. */
function refusalWords(error: unknown): string {
  return error instanceof IbError && error.message !== '' ? error.message : '';
}

/** How far the read of the crash folder got. */
type Read =
  | { readonly state: 'reading' }
  | { readonly state: 'lines'; readonly lines: readonly string[]; readonly cause: CrashCause | null }
  | { readonly state: 'refused'; readonly words: string };

interface ContentProps {
  /** Whether the lines are still coming. */
  readonly reading: boolean;
  readonly lines: readonly string[];
  readonly cause: CrashCause | null;
  /** The words a refusal carried, `''` for one that had none, `null` when nothing was refused. */
  readonly refusal: string | null;
  /** Opens the folder in the file manager, or `null` for a shell that cannot. */
  readonly openFolder: (() => void) | null;
  readonly onClose: () => void;
}

/**
 * What is in the dialog below its name, in each of its states: the line of a known cause, the raw
 * lines in a block that scrolls and wraps (so nothing runs sideways at a shipped width), and the
 * footer's two actions. It draws the dialog's content and nothing around it, so the specimen and a
 * test can draw it as it stands.
 */
export function CrashContent({ reading, lines, cause, refusal, openFolder, onClose }: ContentProps) {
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
        ) : refusal !== null ? (
          <div role="alert" className="grid gap-1">
            <p className="m-0 text-fg-2">{words.refused}</p>
            {refusal === '' ? null : <p className="m-0 text-xs leading-[18px] text-fg-3 [overflow-wrap:anywhere]">{refusal}</p>}
          </div>
        ) : (
          <>
            {cause === null ? null : <p className="m-0 max-w-[72ch] text-fg-2">{words.cause[cause]}</p>}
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
          <Button variant="primary" className="ml-auto" icon={FolderOpen} onClick={openFolder}>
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
}

/**
 * The dialog itself: the window's one crash dialog, opened through the store by the toast of a model
 * stopped outside, by the start page's failed state and by Activity's crash rows. The lines are read
 * when it opens; closing it closes the window's state, and Esc and the scrim close it the same way.
 */
export function CrashDialog({ open, onOpenChange, path, model, reader, openFolder }: CrashDialogProps) {
  const words = crashWordsOf(useI18n().language);
  const [read, setRead] = useState<Read>({ state: 'reading' });

  useEffect(() => {
    if (!open) return undefined;
    if (reader === null) {
      setRead({ state: 'refused', words: '' });
      return undefined;
    }
    let gone = false;
    setRead({ state: 'reading' });
    reader.summary(path).then(
      (summary) => {
        if (gone) return;
        setRead({ state: 'lines', lines: summary.lines, cause: crashCauseOf(summary.lines) });
      },
      (error: unknown) => {
        if (gone) return;
        setRead({ state: 'refused', words: refusalWords(error) });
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
          refusal={read.state === 'refused' ? read.words : null}
          openFolder={openFolder === null ? null : () => void openFolder(path)}
          onClose={() => {
            onOpenChange(false);
          }}
        />
      </DialogContent>
    </Dialog>
  );
}
