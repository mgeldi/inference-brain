// Credentials: the entries of the system keyring the app can fill, by name. The window writes a
// value (a dialog whose field is masked and cleared) and removes one; it never reads one. The shell
// answers which of the names the product uses are stored (a word per name, never a value): the
// Hugging Face token and the names the catalog's models refer to as `@credential:name`. A name added
// here stays listed for the session. A keyring that is locked or out of reach answers for no name,
// and the section says that nothing is known instead of calling a credential "not stored".
import { useState } from 'react';

import { Button } from '../../../components/ui/Button';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../../../components/ui/Dialog';
import { Field, FieldMessage, Input } from '../../../components/ui/Field';
import { Note } from '../../../components/ui/Note';
import { useAppState } from '../../../app/AppContext';
import { useI18n } from '../../../i18n/react';
import type { I18n, MessageKey } from '../../../i18n';
import { SetRow, SetSection } from '../layout';
import { checkCredentialName, credentialReferences, credentialRows, HUGGING_FACE_NAME, type CredentialRow, type NameProblem, type StoredState } from '../model';
import { useRunAction, type SettingMessage } from '../useAction';
import { useCredentials } from '../useCredentials';

export const CREDENTIALS_ID = 'credentials';

function nameProblemText(t: I18n['t'], problem: NameProblem): string {
  switch (problem) {
    case 'empty':
      return t('settings.credentials.nameEmpty');
    case 'chars':
      return t('settings.credentials.nameChars');
    case 'reserved':
      return t('settings.credentials.nameReserved');
  }
}

interface SetDialogProps {
  /** `null` is closed; a name is a credential whose value is being set; `''` adds a new one. */
  readonly target: string | null;
  readonly onClose: () => void;
  readonly onStored: (name: string, message: SettingMessage) => void;
}

/** A name (when new) and a value. The value lives in this dialog's state until the save and is cleared with it. */
function SetValueDialog({ target, onClose, onStored }: SetDialogProps) {
  const { t } = useI18n();
  const run = useRunAction();
  const adding = target === '';
  const [typedName, setTypedName] = useState('');
  const [value, setValue] = useState('');
  const [problems, setProblems] = useState<{ name?: string; value?: string; failure?: string }>({});
  const [busy, setBusy] = useState(false);
  const name = adding ? typedName : (target ?? '');

  const close = (): void => {
    setTypedName('');
    setValue('');
    setProblems({});
    onClose();
  };
  const save = (): void => {
    const nameProblem = adding ? checkCredentialName(typedName) : null;
    const next = {
      ...(nameProblem === null ? {} : { name: nameProblemText(t, nameProblem) }),
      ...(value === '' ? { value: t('settings.credentials.valueEmpty') } : {}),
    };
    setProblems(next);
    if (Object.keys(next).length > 0) return;
    setBusy(true);
    const sent = value;
    setValue('');
    void run({ action: 'store_credential', name, value: sent }).then((outcome) => {
      setBusy(false);
      if (!outcome.ok) {
        setProblems({ failure: outcome.message ?? t('settings.common.saveFailed') });
        return;
      }
      onStored(name, { tone: 'neutral', text: t('settings.credentials.stored') });
      close();
    });
  };

  return (
    <Dialog
      open={target !== null}
      onOpenChange={(open) => {
        if (!open && !busy) close();
      }}
    >
      <DialogContent
        title={adding ? t('settings.credentials.addTitle') : t('settings.credentials.setTitle', { name })}
        description={t('settings.credentials.valueHint')}
        className="w-[min(480px,calc(100vw-32px))]"
      >
        <DialogBody>
          {adding ? (
            <Field label={t('settings.credentials.name')} hint={t('settings.credentials.nameHint')} message={problems.name} tone={problems.name === undefined ? 'neutral' : 'error'}>
              {(control) => (
                <Input
                  {...control}
                  mono
                  autoComplete="off"
                  spellCheck={false}
                  value={typedName}
                  onChange={(event) => {
                    setTypedName(event.target.value);
                  }}
                />
              )}
            </Field>
          ) : null}
          <Field label={t('settings.credentials.value')} message={problems.value ?? problems.failure} tone={problems.value === undefined && problems.failure === undefined ? 'neutral' : 'error'}>
            {(control) => (
              <Input
                {...control}
                type="password"
                mono
                autoComplete="new-password"
                spellCheck={false}
                value={value}
                onChange={(event) => {
                  setValue(event.target.value);
                }}
              />
            )}
          </Field>
        </DialogBody>
        <DialogFooter>
          <Button variant="ghost" disabled={busy} onClick={close}>
            {t('settings.common.cancel')}
          </Button>
          <Button variant="primary" busy={busy} disabled={busy} onClick={save}>
            {t('settings.credentials.save')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function RemoveDialog({ target, onClose, onRemoved }: { readonly target: string | null; readonly onClose: () => void; readonly onRemoved: (name: string, message: SettingMessage) => void }) {
  const { t } = useI18n();
  const run = useRunAction();
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const name = target ?? '';
  const confirm = (): void => {
    setBusy(true);
    void run({ action: 'remove_credential', name }).then((outcome) => {
      setBusy(false);
      if (!outcome.ok) {
        setFailure(outcome.message ?? t('settings.common.saveFailed'));
        return;
      }
      onRemoved(name, { tone: 'neutral', text: t('settings.credentials.removed') });
      setFailure(null);
      onClose();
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
      <DialogContent title={t('settings.credentials.removeTitle', { name })} description={t('settings.credentials.removeBody')}>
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
            {t('settings.credentials.removeConfirm')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

const STATE_KEY = {
  stored: 'settings.credentials.stateStored',
  notStored: 'settings.credentials.stateNotStored',
  unknown: 'settings.credentials.stateUnknown',
} as const satisfies Record<StoredState, MessageKey>;

/** The keyring's answer for one name, as a quiet word. */
function StateWord({ state }: { readonly state: StoredState }) {
  const { dynamic } = useI18n();
  return (
    <span data-state={state} className={state === 'stored' ? 'text-xs font-medium text-fg-2' : 'text-xs text-fg-3'}>
      {dynamic(STATE_KEY[state])}
    </span>
  );
}

export function Credentials() {
  const { t, tn } = useI18n();
  const models = useAppState((state) => state.product?.catalog.models ?? null);
  const [added, setAdded] = useState<readonly string[]>([]);
  const [session, setSession] = useState<Readonly<Record<string, boolean>>>({});
  const [messages, setMessages] = useState<Readonly<Record<string, SettingMessage>>>({});
  const [setting, setSetting] = useState<string | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);

  const references = models === null ? new Map<string, number>() : credentialReferences(models);
  const read = useCredentials([...references.keys()].sort().join('|'));
  const rows = credentialRows(read.view, references, added, session);
  const hint = (row: CredentialRow): string => {
    if (row.name === HUGGING_FACE_NAME) return t('settings.credentials.hfHint');
    return row.models > 0 ? tn('settings.credentials.usedBy', row.models) : t('settings.credentials.added');
  };
  const say = (name: string, message: SettingMessage): void => {
    setMessages((current) => ({ ...current, [name]: message }));
  };
  const nothingKnown = read.view?.keyring === 'unavailable';

  return (
    <SetSection id={CREDENTIALS_ID} title={t('settings.credentials.title')}>
      {nothingKnown ? (
        <Note lead={t('settings.credentials.locked')} className="mb-4">
          {t('settings.credentials.lockedBody')}
        </Note>
      ) : null}
      {read.failed ? (
        <Note lead={t('settings.credentials.readFailed')} className="mb-4">
          {t('settings.credentials.readFailedBody')}
        </Note>
      ) : null}
      {rows.map((row) => (
        <SetRow
          key={row.name}
          id={`credential-${row.name}`}
          label={row.name === HUGGING_FACE_NAME ? t('settings.credentials.hf') : row.name}
          keyName={row.name === HUGGING_FACE_NAME ? row.name : undefined}
          description={hint(row)}
          message={messages[row.name]}
        >
          {read.loaded ? <StateWord state={row.state} /> : null}
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              setSetting(row.name);
            }}
          >
            {t('settings.credentials.setValue')}
          </Button>
          <Button
            variant="danger"
            size="sm"
            disabled={row.state === 'notStored'}
            onClick={() => {
              setRemoving(row.name);
            }}
          >
            {t('settings.credentials.remove')}
          </Button>
        </SetRow>
      ))}
      <SetRow
        id="credential-add"
        label={t('settings.credentials.other')}
        description={t('settings.credentials.otherHint')}
        after={<Note className="mt-1">{t('settings.credentials.fresh')}</Note>}
      >
        <Button
          size="sm"
          onClick={() => {
            setSetting('');
          }}
        >
          {t('settings.credentials.add')}
        </Button>
      </SetRow>
      <SetValueDialog
        target={setting}
        onClose={() => {
          setSetting(null);
        }}
        onStored={(name, message) => {
          setAdded((current) => (current.includes(name) ? current : [...current, name]));
          setSession((current) => ({ ...current, [name]: true }));
          say(name, message);
          read.reload();
        }}
      />
      <RemoveDialog
        target={removing}
        onClose={() => {
          setRemoving(null);
        }}
        onRemoved={(name, message) => {
          setSession((current) => ({ ...current, [name]: false }));
          say(name, message);
          read.reload();
        }}
      />
    </SetSection>
  );
}
