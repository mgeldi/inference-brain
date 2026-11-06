// The optional Hugging Face token. It is a disclosure under the search, closed until it is wanted
// (a gated model asks for one): a masked field and one button. The field is write-only: what is
// typed goes to the system keyring and the field is empty again at once, so the panel can say a
// token was saved, never what it is. Removing it is Settings' job (Credentials), said in words.
import { ChevronDown, ChevronRight, KeyRound } from 'lucide-react';
import { useEffect, useRef } from 'react';

import { Button } from '../../components/ui/Button';
import { Field, Input } from '../../components/ui/Field';
import { Icon } from '../../components/ui/Icon';
import { useI18n } from '../../i18n/react';
import type { HubToken } from './useHubToken';

export function TokenField({ token, note }: { readonly token: HubToken; readonly note: string | null }) {
  const { t } = useI18n();
  const field = useRef<HTMLInputElement>(null);
  const { open } = token;
  // Opened by "add a token" on a gated model: the cursor goes to the field.
  useEffect(() => {
    if (open) field.current?.focus({ preventScroll: false });
  }, [open]);
  const message =
    token.message === null
      ? undefined
      : token.message.kind === 'empty'
        ? t('hf.token.empty')
        : token.message.kind === 'saved'
          ? t('hf.token.saved')
          : token.message.words === ''
            ? t('hf.token.failedNone')
            : t('hf.token.failed', { words: token.message.words });
  const tone = token.message?.kind === 'failed' || token.message?.kind === 'empty' ? 'error' : 'neutral';
  return (
    <div className="grid gap-2">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => {
          token.setOpen(!open);
        }}
        className="inline-flex w-fit items-center gap-1.5 rounded-md text-fg-2 transition-colors duration-(--ib-duration-fast) hover:text-fg"
      >
        <Icon icon={KeyRound} size={14} />
        {t('hf.token.toggle')}
        <Icon icon={open ? ChevronDown : ChevronRight} size={14} className="text-fg-3" />
      </button>
      {note === null ? null : <p className="m-0 text-xs text-warn-fg">{note}</p>}
      {open ? (
        <form
          className="grid gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            token.save();
          }}
        >
          <Field label={t('hf.token.label')} hint={t('hf.token.hint')} message={message} tone={tone}>
            {(control) => (
              <div className="flex items-start gap-1.5">
                <div className="min-w-0 flex-1">
                  <Input
                    {...control}
                    ref={field}
                    mono
                    type="password"
                    autoComplete="new-password"
                    spellCheck={false}
                    placeholder={t('hf.token.placeholder')}
                    value={token.value}
                    onChange={(event) => {
                      token.setValue(event.target.value);
                    }}
                  />
                </div>
                <Button type="submit" busy={token.busy} disabled={token.busy}>
                  {t('hf.token.save')}
                </Button>
              </div>
            )}
          </Field>
        </form>
      ) : null}
    </div>
  );
}
