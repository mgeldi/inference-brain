// The raw arguments of the model: the field, what they override or state twice (the conflicts, in
// the library's words), and the command that will run, with what a raw argument replaced struck and
// what it states marked. The command folds, and is open until someone folds it. The preview of
// arguments that are typed and not saved is the daemon's when it can give one; without it the
// command and the conflicts show what is saved, and the row says so.
import { Check, ChevronDown, Copy, Info, TriangleAlert } from 'lucide-react';
import { Collapsible } from 'radix-ui';
import { memo, useEffect, useState } from 'react';

import { CommandPreview } from '../../../components/domain/CommandPreview';
import { Button } from '../../../components/ui/Button';
import { Textarea } from '../../../components/ui/Field';
import { Icon } from '../../../components/ui/Icon';
import { Note } from '../../../components/ui/Note';
import { useI18n } from '../../../i18n/react';
import { copyText } from '../../../lib/copyText';
import { SPACE } from '../../../lib/symbols';
import { useCopyFeedback } from '../../../lib/useCopyFeedback';
import { settingName } from '../words';
import { RAW_FIELD_ID, RAW_ROW_ID, XRow } from './parts';
import { commandParts, commandText, conflictsOf, joinArgs, sameArgs, splitArgs, type Conflict } from './raw';
import type { ExpertView } from './view';

function ConflictLine({ conflict }: { readonly conflict: Conflict }) {
  const i18n = useI18n();
  const { t } = i18n;
  return (
    <li className="flex items-start gap-2 text-xs text-fg-2">
      <Icon icon={TriangleAlert} size={14} className="mt-0.5 flex-none text-warn" />
      {conflict.kind === 'held' ? (
        <span className="min-w-0 [overflow-wrap:anywhere]">
          <code className="font-mono text-code text-fg">{conflict.arg}</code>
          {SPACE}
          {t('modelExpert.raw.held', { setting: settingName(i18n, conflict.name) })}
        </span>
      ) : (
        <span className="min-w-0 [overflow-wrap:anywhere]">
          <code className="font-mono text-code text-fg">{conflict.field}</code>
          {SPACE}
          {conflict.words}
        </span>
      )}
    </li>
  );
}

/** The raw arguments no typed field holds, as the library lists them: they are appended as written. */
function AppendedList({ args }: { readonly args: readonly string[] }) {
  const { t } = useI18n();
  if (args.length === 0) return null;
  return (
    <div className="grid gap-1">
      <p className="m-0 text-xs text-fg-3">{t('modelExpert.raw.appendedLead')}</p>
      <ul aria-label={t('modelExpert.raw.appended')} className="m-0 grid list-none gap-1 p-0">
        {args.map((arg, index) => (
          <li key={`${String(index)}-${arg}`} className="flex items-start gap-2 text-xs text-fg-2">
            <Icon icon={Info} size={14} className="mt-0.5 flex-none text-fg-3" />
            <code className="min-w-0 font-mono text-code text-fg [overflow-wrap:anywhere]">{arg}</code>
          </li>
        ))}
      </ul>
    </div>
  );
}

function Command({ view }: { readonly view: ExpertView }) {
  const { t, format } = useI18n();
  const { copied, copy } = useCopyFeedback();
  const spans = view.preview?.effective_args ?? [];
  // The copy keeps the whole command; the drawing shows a script as its length.
  const embedded = (chars: number): string => t('modelExpert.raw.embedded', { count: format.number(chars) });
  const program = view.detail.row.backend_program;
  return (
    <Collapsible.Root defaultOpen className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-1.5">
      <div className="flex items-center gap-2">
        <Collapsible.Trigger className="group/fold inline-flex items-center gap-1 rounded-sm text-xs font-medium text-fg-2 hover:text-fg">
          <Icon icon={ChevronDown} size={14} className="transition-transform duration-(--ib-duration-fast) group-data-[state=closed]/fold:-rotate-90" />
          {t('modelExpert.raw.command')}
        </Collapsible.Trigger>
        {spans.length === 0 ? null : (
          <Button
            size="sm"
            variant="ghost"
            className="ml-auto"
            icon={copied ? Check : Copy}
            onClick={() => {
              void copy(() => copyText(commandText(spans, program)));
            }}
          >
            {copied ? t('modelExpert.raw.copied') : t('modelExpert.raw.copy')}
          </Button>
        )}
      </div>
      <Collapsible.Content className="grid min-w-0 grid-cols-[minmax(0,1fr)] gap-1.5">
        {spans.length === 0 ? (
          <p className="m-0 text-xs text-fg-3">{t('modelExpert.raw.empty')}</p>
        ) : (
          <>
            <CommandPreview
              parts={commandParts(spans, program, embedded)}
              label={t('modelExpert.raw.commandLabel')}
              overrideLabel={t('modelExpert.raw.argument')}
              replacedLabel={t('modelExpert.raw.replaced')}
            />
            <p className="m-0 text-xs text-fg-3">
              {t('modelExpert.raw.marked')}
              {SPACE}
              {t('modelExpert.raw.struck')}
            </p>
          </>
        )}
      </Collapsible.Content>
    </Collapsible.Root>
  );
}

export const RawRow = memo(function RawRow({ view }: { readonly view: ExpertView }) {
  const { t } = useI18n();
  const { detail } = view;
  const effective = detail.stagedArgs ?? detail.savedArgs;
  const [draft, setDraft] = useState(() => joinArgs(effective));
  // What is staged moved without the person typing (a discard, an apply): the field follows it.
  useEffect(() => {
    setDraft((before) => (sameArgs(splitArgs(before), effective) ? before : joinArgs(effective)));
  }, [effective]);
  const conflicts = conflictsOf(view.preview);
  const unseen = detail.stagedArgs !== null && !detail.previewsArgs;
  return (
    <XRow id={RAW_ROW_ID} title={t('modelExpert.raw.title')} hint={t('modelExpert.raw.hint')}>
      <Textarea
        id={RAW_FIELD_ID}
        aria-label={t('modelExpert.raw.label')}
        placeholder={t('modelExpert.raw.placeholder')}
        value={draft}
        disabled={view.busy}
        onChange={(event) => {
          const text = event.target.value;
          setDraft(text);
          detail.setArgs(splitArgs(text));
        }}
      />
      {unseen ? <Note>{t('modelExpert.raw.notPreviewed')}</Note> : null}
      {/* The background service refuses arguments it cannot run as typed (an option it sets itself):
          the refusal stands at the field, and Apply waits until the field is changed. */}
      {detail.stagedArgs !== null && detail.error !== null && detail.error !== '' ? (
        <Note tone="warn" lead={t('modelExpert.raw.refused')}>
          {detail.error}
        </Note>
      ) : null}
      {conflicts.length === 0 ? null : (
        <ul aria-label={t('modelExpert.raw.conflicts')} className="m-0 grid list-none gap-1 p-0">
          {conflicts.map((conflict) => (
            <ConflictLine key={conflict.kind === 'held' ? `held-${conflict.name}` : `note-${conflict.field}-${conflict.value}`} conflict={conflict} />
          ))}
        </ul>
      )}
      <AppendedList args={view.preview?.untyped_args ?? []} />
      <Command view={view} />
    </XRow>
  );
});
