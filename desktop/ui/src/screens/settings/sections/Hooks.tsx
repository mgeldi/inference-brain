// Hooks before the start (Expert): calls to another program on this PC that holds the GPU, sent
// before a model starts. They are the catalog's `pre_start_hooks`; the daemon accepts only plain
// HTTP on the loopback, so the dialog checks the same rules at its fields. The last answer of each
// hook is read from the daemon's recent events, and says "none recently" when there is none.
import { Ellipsis, Pencil, Plus, Trash2, TriangleAlert } from 'lucide-react';
import { DropdownMenu } from 'radix-ui';
import { useState } from 'react';

import type { DaemonEvents } from '../../../api';
import { useAppState } from '../../../app/AppContext';
import { StateGlyph } from '../../../components/state/StateGlyph';
import { Button, IconButton } from '../../../components/ui/Button';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../../../components/ui/Dialog';
import { Field, FieldMessage, Input } from '../../../components/ui/Field';
import { Icon } from '../../../components/ui/Icon';
import { MENU_ITEM, MENU_PANEL } from '../../../components/ui/menuStyles';
import { Cell, Columns, HeadCell, Row, Table, TableFooter, TableFrame } from '../../../components/ui/Table';
import { useI18n } from '../../../i18n/react';
import type { I18n, MessageKey } from '../../../i18n';
import { cn } from '../../../lib/cn';
import { SetSection } from '../layout';
import {
  DEFAULT_HOOK_SECONDS,
  KEYS,
  checkHook,
  hookToWire,
  hooksOf,
  lastAnswer,
  type HookAnswer,
  type HookEntry,
  type HookField,
  type HookProblem,
} from '../model';
import { useRunAction } from '../useAction';

export const HOOKS_ID = 'hooks';

const NO_EVENTS: DaemonEvents['events'] = [];
const MS_PER_SECOND = 1000;

const PROBLEM_TEXT: Readonly<Record<HookProblem, MessageKey>> = {
  nameEmpty: 'settings.hooks.errNameEmpty',
  name: 'settings.hooks.errName',
  nameTaken: 'settings.hooks.errNameTaken',
  urlEmpty: 'settings.hooks.errUrlEmpty',
  urlScheme: 'settings.hooks.errUrlScheme',
  urlSpace: 'settings.hooks.errUrlSpace',
  urlLogin: 'settings.hooks.errUrlLogin',
  urlHost: 'settings.hooks.errUrlHost',
  urlFragment: 'settings.hooks.errUrlFragment',
  urlPort: 'settings.hooks.errUrlPort',
  timeout: 'settings.hooks.errTimeout',
  skip: 'settings.hooks.errSkip',
};

interface HookDialogProps {
  /** `null` is closed, `'new'` adds, an entry edits it. */
  readonly target: HookEntry | 'new' | null;
  readonly hooks: readonly HookEntry[];
  readonly models: readonly string[];
  readonly onClose: () => void;
}

function secondsText(milliseconds: number): string {
  return String(milliseconds / MS_PER_SECOND);
}

function HookDialog({ target, hooks, models, onClose }: HookDialogProps) {
  const { t, dynamic } = useI18n();
  const run = useRunAction();
  const editing = target !== null && target !== 'new' ? target : null;
  const [draft, setDraft] = useState({ name: '', url: '', timeout: '', skip: '' });
  const [seen, setSeen] = useState<string | null>(null);
  const [submitted, setSubmitted] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);

  // The form starts from the hook being edited each time the dialog opens for a different target.
  const key = editing?.name ?? (target === 'new' ? '\u0000new' : null);
  if (key !== seen) {
    setSeen(key);
    setSubmitted(false);
    setFailure(null);
    setDraft(
      editing === null
        ? { name: '', url: '', timeout: '', skip: '' }
        : { name: editing.name, url: editing.url, timeout: secondsText(editing.timeoutMs), skip: editing.skipModels.join(', ') },
    );
  }

  const taken = hooks.filter((hook) => hook.name !== editing?.name).map((hook) => hook.name);
  const check = checkHook(draft, taken, models);
  const problem = (field: HookField): string | undefined => {
    const found = check.problems[field];
    if (!submitted || found === undefined) return undefined;
    return found === 'skip' ? t('settings.hooks.errSkip', { keys: check.unknownModels.join(', ') }) : dynamic(PROBLEM_TEXT[found]);
  };
  const change = (field: keyof typeof draft) => (value: string) => {
    setDraft((current) => ({ ...current, [field]: value }));
  };

  const save = (): void => {
    setSubmitted(true);
    const hook = check.hook;
    if (hook === null) return;
    const next = editing === null ? [...hooks, hook] : hooks.map((existing) => (existing.name === editing.name ? hook : existing));
    setBusy(true);
    setFailure(null);
    void run({ action: 'save_settings', settings: { [KEYS.hooks]: next.map(hookToWire) } }).then((outcome) => {
      setBusy(false);
      if (outcome.ok) onClose();
      else setFailure(outcome.message ?? t('settings.common.saveFailed'));
    });
  };

  return (
    <Dialog
      open={target !== null}
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      <DialogContent title={editing === null ? t('settings.hooks.dialogAdd') : t('settings.hooks.dialogEdit', { name: editing.name })} className="w-[min(520px,calc(100vw-32px))]">
        <DialogBody>
          <Field label={t('settings.hooks.fieldName')} hint={t('settings.hooks.fieldNameHint')} message={problem('name')} tone={problem('name') === undefined ? 'neutral' : 'error'}>
            {(control) => (
              <Input {...control} mono autoComplete="off" spellCheck={false} value={draft.name} onChange={(event) => { change('name')(event.target.value); }} />
            )}
          </Field>
          <Field label={t('settings.hooks.fieldUrl')} hint={t('settings.hooks.fieldUrlHint')} message={problem('url')} tone={problem('url') === undefined ? 'neutral' : 'error'}>
            {(control) => (
              <Input {...control} mono autoComplete="off" spellCheck={false} value={draft.url} onChange={(event) => { change('url')(event.target.value); }} />
            )}
          </Field>
          <Field label={t('settings.hooks.fieldTimeout')} hint={t('settings.hooks.fieldTimeoutHint')} message={problem('timeout')} tone={problem('timeout') === undefined ? 'neutral' : 'error'}>
            {(control) => (
              <Input {...control} numeric inputMode="decimal" autoComplete="off" className="w-24" value={draft.timeout} placeholder={String(DEFAULT_HOOK_SECONDS)} onChange={(event) => { change('timeout')(event.target.value); }} />
            )}
          </Field>
          <Field label={t('settings.hooks.fieldSkip')} hint={t('settings.hooks.fieldSkipHint')} message={problem('skip')} tone={problem('skip') === undefined ? 'neutral' : 'error'}>
            {(control) => (
              <Input {...control} mono autoComplete="off" spellCheck={false} value={draft.skip} onChange={(event) => { change('skip')(event.target.value); }} />
            )}
          </Field>
          {failure === null ? null : <FieldMessage tone="error">{failure}</FieldMessage>}
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" disabled={busy} onClick={onClose}>
            {t('settings.common.cancel')}
          </Button>
          <Button variant="primary" busy={busy} disabled={busy} onClick={save}>
            {t('settings.hooks.save')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function RemoveHookDialog({ target, hooks, onClose }: { readonly target: HookEntry | null; readonly hooks: readonly HookEntry[]; readonly onClose: () => void }) {
  const { t } = useI18n();
  const run = useRunAction();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const name = target?.name ?? '';
  const confirm = (): void => {
    const rest = hooks.filter((hook) => hook.name !== name);
    setBusy(true);
    void run({ action: 'save_settings', settings: { [KEYS.hooks]: rest.length === 0 ? null : rest.map(hookToWire) } }).then((outcome) => {
      setBusy(false);
      if (outcome.ok) {
        setFailure(null);
        onClose();
      } else setFailure(outcome.message ?? t('settings.common.saveFailed'));
    });
  };
  return (
    <Dialog
      open={target !== null}
      onOpenChange={(open) => {
        if (!open && !busy) {
          setFailure(null);
          onClose();
        }
      }}
    >
      <DialogContent title={t('settings.hooks.removeTitle', { name })} description={t('settings.hooks.removeBody')}>
        {failure === null ? <div className="h-3" /> : (
          <DialogBody className="py-2">
            <FieldMessage tone="error">{failure}</FieldMessage>
          </DialogBody>
        )}
        <DialogFooter>
          <Button variant="ghost" disabled={busy} onClick={onClose}>
            {t('settings.common.cancel')}
          </Button>
          <Button variant="danger" busy={busy} disabled={busy} onClick={confirm}>
            {t('settings.hooks.removeConfirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function answerWords(t: I18n['t'], answer: HookAnswer): string {
  switch (answer.kind) {
    case 'released':
      return t('settings.hooks.released', { status: answer.status });
    case 'notRunning':
      return t('settings.hooks.notRunning');
    case 'timedOut':
      return t('settings.hooks.timedOut');
    case 'refused':
      return t('settings.hooks.refused', { status: answer.status });
    case 'failed':
      return t('settings.hooks.failed');
  }
}

function LastAnswer({ name }: { readonly name: string }) {
  const { t, format } = useI18n();
  const events = useAppState((state) => state.dashboard?.events?.events ?? NO_EVENTS);
  const sampled = useAppState((state) => state.dashboard?.sampled_at_ms ?? null);
  const answer = lastAnswer(name, events);
  if (answer === null) return <span className="text-fg-3">{t('settings.hooks.never')}</span>;
  const words = answerWords(t, answer);
  const ago = sampled === null ? null : t('settings.hooks.ago', { time: format.ago(sampled - answer.at) });
  const good = answer.kind === 'released';
  const trouble = answer.kind === 'timedOut' || answer.kind === 'refused' || answer.kind === 'failed';
  return (
    <span className="flex min-w-0 items-center gap-1.5 text-xs" title={answer.kind === 'failed' ? answer.detail : undefined}>
      {good ? <StateGlyph name="ready" size={12} /> : trouble ? <Icon icon={TriangleAlert} size={14} className="text-warn" /> : <StateGlyph name="stopped" size={12} />}
      <span className="grid min-w-0 leading-4">
        <span className={cn('truncate', trouble ? 'text-warn-fg' : 'text-fg-2')}>{words}</span>
        {ago === null ? null : <span className="truncate text-fg-3">{ago}</span>}
      </span>
    </span>
  );
}

function HookActions({ hook, onEdit, onRemove }: { readonly hook: HookEntry; readonly onEdit: () => void; readonly onRemove: () => void }) {
  const { t } = useI18n();
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <IconButton dense icon={Ellipsis} label={t('settings.hooks.actionsFor', { name: hook.name })} />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align="end" sideOffset={4} className={cn(MENU_PANEL, 'z-(--ib-z-popover) min-w-[160px] data-[state=open]:animate-enter')}>
          <DropdownMenu.Item className={MENU_ITEM} onSelect={onEdit}>
            <Icon icon={Pencil} size={14} className="text-fg-3" />
            {t('settings.hooks.edit')}
          </DropdownMenu.Item>
          <DropdownMenu.Item className={cn(MENU_ITEM, 'text-bad-fg')} onSelect={onRemove}>
            <Icon icon={Trash2} size={14} />
            {t('settings.hooks.remove')}
          </DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

export function Hooks() {
  const { t, format } = useI18n();
  const settings = useAppState((state) => state.product?.catalog.settings ?? null);
  const modelKeys = useAppState((state) => state.product?.catalog.models ?? null);
  const hooks = settings === null ? [] : hooksOf(settings);
  const [target, setTarget] = useState<HookEntry | 'new' | null>(null);
  const [removing, setRemoving] = useState<HookEntry | null>(null);
  const keys = (modelKeys ?? []).map((model) => model.key);

  return (
    <SetSection id={HOOKS_ID} title={t('settings.hooks.title')} meta={KEYS.hooks} bare>
      <TableFrame>
        <Table aria-label={t('settings.hooks.title')}>
          <Columns widths={['22%', undefined, '84px', '28%', '48px']} />
          <thead>
            <tr>
              <HeadCell>{t('settings.hooks.name')}</HeadCell>
              <HeadCell>{t('settings.hooks.address')}</HeadCell>
              <HeadCell align="right">{t('settings.hooks.limit')}</HeadCell>
              <HeadCell>{t('settings.hooks.last')}</HeadCell>
              <HeadCell>
                <span className="sr-only">{t('settings.hooks.actions')}</span>
              </HeadCell>
            </tr>
          </thead>
          <tbody>
            {hooks.length === 0 ? (
              <Row>
                <Cell colSpan={5} className="text-fg-3">
                  {t('settings.hooks.none')}
                </Cell>
              </Row>
            ) : (
              hooks.map((hook) => (
                <Row key={hook.name}>
                  <Cell className="truncate font-mono text-code" title={hook.name}>
                    {hook.name}
                  </Cell>
                  <Cell muted className="truncate font-mono text-code" title={hook.url}>
                    {hook.url}
                  </Cell>
                  <Cell align="right" numeric muted>
                    {format.duration(hook.timeoutMs)}
                  </Cell>
                  <Cell>
                    <LastAnswer name={hook.name} />
                  </Cell>
                  <Cell className="text-right">
                    <HookActions
                      hook={hook}
                      onEdit={() => {
                        setTarget(hook);
                      }}
                      onRemove={() => {
                        setRemoving(hook);
                      }}
                    />
                  </Cell>
                </Row>
              ))
            )}
          </tbody>
        </Table>
        <TableFooter>
          <Button
            variant="ghost"
            size="sm"
            icon={Plus}
            onClick={() => {
              setTarget('new');
            }}
          >
            {t('settings.hooks.add')}
          </Button>
          <span className="text-fg-3">{t('settings.hooks.footer')}</span>
        </TableFooter>
      </TableFrame>
      <HookDialog
        target={target}
        hooks={hooks}
        models={keys}
        onClose={() => {
          setTarget(null);
        }}
      />
      <RemoveHookDialog
        target={removing}
        hooks={hooks}
        onClose={() => {
          setRemoving(null);
        }}
      />
    </SetSection>
  );
}

