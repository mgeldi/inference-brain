// The two names of the model, as text rows of the Expert view: what the window calls it (`display_name`)
// and what an app sends to ask for it (`alias`, one name or several separated by commas). They are
// staged like the other edits and saved by the bar. A name for apps that another model, a role or
// the id another model reports under already has is named under the field before anything is
// saved; the daemon's own refusal still lands in the bar for what the page cannot see.
import { useId } from 'react';

import { Card } from '../../../components/ui/Card';
import { FieldMessage, Input } from '../../../components/ui/Field';
import { useI18n } from '../../../i18n/react';
import type { AliasProblem } from '../identity';
import { settled, type Settled } from '../settled';
import { XRow } from './parts';

export const IDENTITY_ID = 'md-identity';

/** The sentence for a name for apps that cannot be used. */
function problemWords(t: ReturnType<typeof useI18n>['t'], problem: AliasProblem): string {
  switch (problem.kind) {
    case 'empty':
      return t('modelExpert.identity.aliasEmpty');
    case 'taken':
      return t('modelExpert.identity.aliasTaken', { name: problem.name, model: problem.owner });
    case 'role':
      return t('modelExpert.identity.aliasRole', { name: problem.name });
  }
}

export const IdentityCard = settled(function IdentityCard({ detail }: { readonly detail: Settled }) {
  const { t } = useI18n();
  const { identity, row } = detail;
  const busy = detail.apply.busy;
  const nameId = useId();
  const aliasId = useId();
  const aliasMessageId = `${aliasId}-message`;
  const problem = identity.aliasProblem === null ? null : problemWords(t, identity.aliasProblem);
  return (
    <Card id={IDENTITY_ID} aria-label={t('modelExpert.identity.title')} className="divide-y divide-line">
      <XRow id="md-x-name" title={t('modelExpert.identity.name')} titleId={nameId} hint={t('modelExpert.identity.nameHint', { key: row.key })}>
        <Input
          aria-labelledby={nameId}
          autoComplete="off"
          spellCheck={false}
          placeholder={row.key}
          value={identity.nameText}
          disabled={busy}
          onChange={(event) => {
            detail.setName(event.target.value);
          }}
        />
      </XRow>
      <XRow id="md-x-alias" title={t('modelExpert.identity.alias')} titleId={aliasId} hint={t('modelExpert.identity.aliasHint')}>
        <Input
          mono
          aria-labelledby={aliasId}
          autoComplete="off"
          spellCheck={false}
          value={identity.aliasText}
          disabled={busy}
          aria-invalid={problem === null ? undefined : true}
          aria-describedby={problem === null ? undefined : aliasMessageId}
          onChange={(event) => {
            detail.setAlias(event.target.value);
          }}
        />
        {problem === null ? null : (
          <FieldMessage id={aliasMessageId} tone="error">
            {problem}
          </FieldMessage>
        )}
      </XRow>
      {/* One line under both fields (F15), true of the code that writes them: `edit_model`
          (src/product/catalog.rs) keeps `key`, `backend_kind` and `backend_runtime`, the speed
          history's profile id and the prompt-cache identity are digests of the key, the artifacts,
          the arguments and the environment (`--alias` among the ignored values of src/identity.rs),
          and only the name for apps is a name an app sends (src/config/mod.rs `resolve_model`). */}
      <p className="m-0 px-4 py-3 text-xs leading-5 text-fg-3">{t('modelExpert.identity.saved')}</p>
    </Card>
  );
});
