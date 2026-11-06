import { TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';

import { Button } from '../ui/Button';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../ui/Dialog';
import { Icon } from '../ui/Icon';
import { argvParts } from './argvDiff';
import { CommandPreview } from './CommandPreview';

/** One id an edit moves (the speed history of a launch, the key of its saved conversations). */
export interface IdentityLine {
  readonly label: string;
  readonly changed: boolean;
  /** The word beside the label: "new" or "unchanged". */
  readonly state: string;
}

interface ArgvDiffDialogProps {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly title: string;
  readonly description: string;
  readonly closeLabel: string;
  /** The arguments as the catalog states them now, and after the edit. */
  readonly from: readonly string[];
  readonly to: readonly string[];
  /** What leaves the arguments, one entry per occurrence (an option and its value, joined by a space). */
  readonly lifted: readonly string[];
  readonly beforeLabel: string;
  readonly afterLabel: string;
  /** Says what the struck parts are ("taken out of the arguments"). */
  readonly struckNote: string;
  /** Read out before a struck part by assistive technology. */
  readonly struckLabel: string;
  /** Shown instead of an empty argument list. */
  readonly emptyLabel: string;
  /** The ids the edit moves; the heading is `identityTitle`. */
  readonly identity?: readonly IdentityLine[];
  readonly identityTitle?: string;
  readonly confirmLabel: string;
  readonly cancelLabel: string;
  readonly onConfirm: () => void;
}

function Block({ label, tokens, lifted, empty, struck }: {
  readonly label: string;
  readonly tokens: readonly string[];
  readonly lifted: readonly string[];
  readonly empty: string;
  readonly struck: string;
}): ReactNode {
  return (
    <div className="grid gap-1.5">
      <span className="text-xs font-medium text-fg-2">{label}</span>
      {tokens.length === 0 ? (
        <p className="m-0 rounded-lg border border-line bg-field px-3 py-2.5 text-fg-3">{empty}</p>
      ) : (
        <CommandPreview parts={argvParts(tokens, lifted)} label={label} overrideLabel={struck} replacedLabel={struck} />
      )}
    </div>
  );
}

/**
 * The one-time change of a model's arguments, shown before it is saved: the arguments before and
 * after, with what the profile takes over struck, and the ids the edit moves. It decides nothing:
 * the caller saves on `onConfirm`. Shared by the Simple and the Expert view of a model.
 */
export function ArgvDiffDialog({
  open,
  onOpenChange,
  title,
  description,
  closeLabel,
  from,
  to,
  lifted,
  beforeLabel,
  afterLabel,
  struckNote,
  struckLabel,
  emptyLabel,
  identity = [],
  identityTitle,
  confirmLabel,
  cancelLabel,
  onConfirm,
}: ArgvDiffDialogProps) {
  const moved = identity.filter((line) => line.changed);
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        title={title}
        description={description}
        closeLabel={closeLabel}
        icon={<Icon icon={TriangleAlert} size={20} className="text-warn" />}
      >
        <DialogBody>
          <Block label={beforeLabel} tokens={from} lifted={lifted} empty={emptyLabel} struck={struckLabel} />
          <Block label={afterLabel} tokens={to} lifted={[]} empty={emptyLabel} struck={struckLabel} />
          <p className="m-0 text-xs text-fg-3">{struckNote}</p>
          {moved.length > 0 && identityTitle !== undefined ? (
            <div className="grid gap-1">
              <span className="text-xs font-medium text-fg-2">{identityTitle}</span>
              <ul className="m-0 grid list-none gap-0.5 p-0 text-fg-2">
                {moved.map((line) => (
                  <li key={line.label} className="flex items-center gap-2">
                    <span>{line.label}</span>
                    <span className="ml-auto text-fg-3">{line.state}</span>
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
        </DialogBody>
        <DialogFooter>
          <Button
            variant="ghost"
            className="ml-auto"
            onClick={() => {
              onOpenChange(false);
            }}
          >
            {cancelLabel}
          </Button>
          <Button variant="primary" onClick={onConfirm}>
            {confirmLabel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
