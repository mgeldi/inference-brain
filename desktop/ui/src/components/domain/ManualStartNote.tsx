import { cn } from '../../lib/cn';
import { Note } from '../ui/Note';
import { CopyRow } from './CopyRow';

interface ManualStartNoteProps {
  /** What is the case: the session runs no autostart entries. */
  readonly lead: string;
  /** What to do with the line, and what decides whether it starts the app. */
  readonly body: string;
  /** The exact line to add, with the program's absolute path. */
  readonly line: string;
  /** Name of the copy button ("Copy line"). */
  readonly copyLabel: string;
  /** The word announced after a copy ("Copied"). */
  readonly copiedLabel: string;
  /** Does the copying; throws when the clipboard does not take the text. */
  readonly onCopy: (value: string) => Promise<void> | void;
  readonly className?: string;
}

/**
 * What a session that starts no autostart entries needs: the sentence, and the line to add to the
 * compositor's own startup list in a field with a copy button. The line is shown whole, on as many
 * lines as it takes: the person has to be able to read what they paste into a config.
 */
export function ManualStartNote({ lead, body, line, copyLabel, copiedLabel, onCopy, className }: ManualStartNoteProps) {
  return (
    <div className={cn('mt-1 grid gap-2', className)}>
      <Note lead={lead}>{body}</Note>
      <CopyRow value={line} wrap copyLabel={copyLabel} copiedLabel={copiedLabel} onCopy={onCopy} />
    </div>
  );
}
