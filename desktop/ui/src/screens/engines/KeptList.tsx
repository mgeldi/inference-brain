// The models a move left where they were (EN5), as the remove dialog and the move dialog both show
// them: one sentence that says how many went and where, then one line per row that stays — the name a
// person knows the model by, and why it stays — and, where the caller has one, the line that says what
// that means for the build.
import { FieldMessage } from '../../components/ui/Field';
import { MIDDLE_DOT } from '../../lib/symbols';
import type { KeptLine } from './moveModels';

interface KeptListProps {
  readonly lead: string;
  /** `warn` while some rows went, `error` when none could. */
  readonly tone: 'warn' | 'error';
  readonly lines: readonly KeptLine[];
  /** What it means for the build (it was not removed), or nothing. */
  readonly note?: string;
}

export function KeptList({ lead, tone, lines, note }: KeptListProps) {
  return (
    <div className="grid gap-1.5" data-kept>
      <FieldMessage tone={tone}>{lead}</FieldMessage>
      <ul className="m-0 grid list-none gap-1 p-0 pl-5 text-xs leading-4">
        {lines.map((line, index) => (
          <li key={`${line.name}-${String(index)}`} className="min-w-0 break-words">
            <span className="font-medium text-fg">{line.name}</span>
            <span className="text-fg-3">
              {' '}
              {MIDDLE_DOT} {line.reason}
            </span>
          </li>
        ))}
      </ul>
      {note === undefined ? null : <span className="pl-5 text-xs leading-4 text-fg-3">{note}</span>}
    </div>
  );
}
