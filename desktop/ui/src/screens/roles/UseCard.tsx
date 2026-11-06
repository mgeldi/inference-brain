// "How apps use a role": the example request for the chosen role, with the public port's current
// address, ready to copy. It never carries the key: where the port asks for one, the example says
// what goes in its place. A role the approval sidecar serves is addressed to the sidecar's port.
import { Check, Copy } from 'lucide-react';
import { Fragment } from 'react';

import { IconButton } from '../../components/ui/Button';
import { Card, CardBody, CardHeader } from '../../components/ui/Card';
import { Note } from '../../components/ui/Note';
import { copyText } from '../../lib/copyText';
import { useCopyFeedback } from '../../lib/useCopyFeedback';
import { useI18n } from '../../i18n/react';
import { SLASH_SEPARATOR } from '../../lib/symbols';
import { exampleParts } from './model';

/** The route of the model list, where every role name is listed with its model. */
const MODELS_ROUTE = '/v1/models';

/** A line that may break after each slash and nowhere else: an address stays readable when it wraps. */
function Breakable({ text }: { readonly text: string }) {
  const pieces = text.split(SLASH_SEPARATOR);
  return (
    <>
      {pieces.map((piece, index) => (
        // The pieces are one line cut at its slashes; the position is the identity.
        <Fragment key={index}>
          {piece}
          {index < pieces.length - 1 ? (
            <>
              {SLASH_SEPARATOR}
              <wbr />
            </>
          ) : null}
        </Fragment>
      ))}
    </>
  );
}

interface UseCardProps {
  /** The role the example is for. */
  readonly role: string;
  /** `http://127.0.0.1:8081/v1`, or `null` while the port has not been read. */
  readonly address: string | null;
  /** The port asks for a key. */
  readonly keyNeeded: boolean;
  /** The port is open. */
  readonly listening: boolean;
  /** The role is the approval sidecar's, and the address is the sidecar's own. */
  readonly ownPort: boolean;
}

export function UseCard({ role, address, keyNeeded, listening, ownPort }: UseCardProps) {
  const { t } = useI18n();
  const { copied, copy } = useCopyFeedback();
  const parts = exampleParts({ role, address, keyNeeded });
  const [first = '', ...others] = parts.head.split('\n');
  const [before = '', after = ''] = t('roles.use.listed', { path: MODELS_ROUTE }).split(MODELS_ROUTE);
  return (
    <Card aria-labelledby="roles-use-title">
      <CardHeader level={2} title={<span id="roles-use-title">{t('roles.use.title')}</span>} />
      <CardBody className="grid gap-3">
        <p className="m-0 text-fg-2">{t('roles.use.lead')}</p>
        <div className="relative">
          <div
            role="group"
            aria-label={t('roles.use.example')}
            data-example=""
            className="rounded-lg border border-line bg-field px-3 py-2.5 font-mono text-code whitespace-pre-wrap text-fg-2 [overflow-wrap:anywhere]"
          >
            <span className="block pr-7">
              <Breakable text={first} />
            </span>
            {others.join('\n')}
            <b className="font-medium text-fg">{parts.role}</b>
            {parts.tail}
          </div>
          <span aria-live="polite" className="sr-only">
            {copied ? t('roles.use.copied') : null}
          </span>
          <IconButton
            icon={copied ? Check : Copy}
            label={t('roles.use.copy')}
            dense
            done={copied}
            className="absolute top-1 right-1"
            onClick={() => {
              void copy(() => copyText(`${parts.head}${parts.role}${parts.tail}`));
            }}
          />
        </div>
        <p className="m-0 text-xs leading-[18px] text-fg-3">
          {before}
          <code className="font-mono text-code">{MODELS_ROUTE}</code>
          {after}
        </p>
        {ownPort ? <Note>{t('roles.use.ownPort')}</Note> : null}
        {address === null ? <Note>{t('roles.use.noAddress')}</Note> : null}
        {address !== null && !listening ? <Note>{t('roles.use.notListening')}</Note> : null}
        {keyNeeded ? <Note>{t('roles.use.key')}</Note> : null}
      </CardBody>
    </Card>
  );
}
