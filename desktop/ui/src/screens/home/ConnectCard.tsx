// The Connect card: the three values an app needs (address, model, key) and, under them, the way to
// try them. The key is masked, shown for thirty seconds on request and copied by the shell: this
// file never holds the token. While the model does not answer the values dim but stay copyable,
// and the line below says when they will work again.
import { Clock, Info } from 'lucide-react';
import type { ReactNode } from 'react';

import { KeyValueRow } from '../../components/domain/KeyValueRow';
import { TokenField } from '../../components/domain/TokenField';
import { Card, CardHeader } from '../../components/ui/Card';
import { Icon } from '../../components/ui/Icon';
import { InfoBubble } from '../../components/ui/InfoBubble';
import { useApi } from '../../app/AppContext';
import { useI18n } from '../../i18n/react';
import type { MessageKey } from '../../i18n';
import { MASK_BULLET } from '../../lib/symbols';

/** Why the values do not answer right now; `null` while they do. */
export type WaitKind = 'none' | 'loading' | 'restoring' | 'sleeping' | 'paused' | 'lent' | 'stopped';

const WAIT_TEXT: Readonly<Record<WaitKind, MessageKey>> = {
  none: 'home.wait.none',
  loading: 'home.wait.loading',
  restoring: 'home.wait.restoring',
  sleeping: 'home.wait.sleeping',
  paused: 'home.wait.paused',
  lent: 'home.wait.lent',
  stopped: 'home.wait.stopped',
};

/** How many bullets stand for the key: a constant, so that the mask says nothing about the value. */
const MASK_LENGTH = 24;

interface ConnectCardProps {
  /** `http://127.0.0.1:8081/v1`, or `null` while the port has not been read. */
  readonly address: string | null;
  /**
   * The name apps send as `model`, and the further names the same model answers to: the row shows
   * the first — the one to send — with the rest counted in `+N` and named in its tooltip; copy
   * copies the first. `null` while no model is loaded.
   */
  readonly model: { readonly served: string; readonly extra: readonly string[] } | null;
  /** The public port needs no key. */
  readonly keyNotRequired: boolean;
  readonly dimAddress: boolean;
  readonly dimModel: boolean;
  readonly wait: WaitKind | null;
  /** The quick test, drawn under the values when the model can answer. */
  readonly children?: ReactNode;
  /** Writes a value to the clipboard; throws when the system refuses. */
  readonly onCopy: (value: string) => Promise<void>;
}

function Wait({ kind }: { readonly kind: WaitKind }) {
  const { dynamic } = useI18n();
  return (
    <p className="m-0 flex items-start gap-2 border-t border-line px-4 py-2.5 text-xs leading-[18px] text-fg-3">
      <Icon icon={kind === 'none' ? Info : Clock} size={14} className="mt-0.5" />
      <span>{dynamic(WAIT_TEXT[kind])}</span>
    </p>
  );
}

const nothing = (): void => undefined;

/** A row whose value is a sentence, not a literal: sans, dim, nothing to copy. */
function SentenceRow({ label, children }: { readonly label: string; readonly children: string }) {
  return (
    <KeyValueRow
      label={label}
      value=""
      valueSlot={<span className="font-sans text-sm text-fg-3">{children}</span>}
      copyable={false}
      copyLabel=""
      copiedLabel=""
      onCopy={nothing}
    />
  );
}

/** The Connect card. */
export function ConnectCard({ address, model, keyNotRequired, dimAddress, dimModel, wait, children, onCopy }: ConnectCardProps) {
  const { t, format } = useI18n();
  const api = useApi();
  const copied = t('a11y.copied');
  return (
    <Card aria-labelledby="home-connect">
      <CardHeader
        level={2}
        title={<span id="home-connect">{t('home.connect.title')}</span>}
        meta={
          <>
            {t('home.connect.compatible')}
            <InfoBubble label={t('home.connect.infoLabel')}>{t('home.connect.info')}</InfoBubble>
          </>
        }
      />
      <div>
        {address === null ? (
          <SentenceRow label={t('home.connect.address')}>{t('home.connect.addressUnknown')}</SentenceRow>
        ) : (
          <KeyValueRow label={t('home.connect.address')} value={address} dim={dimAddress} copyLabel={t('home.connect.copyAddress')} copiedLabel={copied} onCopy={onCopy} />
        )}
        {model === null ? (
          <SentenceRow label={t('home.connect.model')}>{t('home.connect.modelNone')}</SentenceRow>
        ) : (
          <KeyValueRow
            label={t('home.connect.model')}
            value={model.served}
            dim={dimModel}
            copyLabel={t('home.connect.copyModel')}
            copiedLabel={copied}
            onCopy={onCopy}
            valueTitle={model.extra.length === 0 ? undefined : t('home.connect.modelMoreTip', { names: [model.served, ...model.extra].join(', ') })}
            valueSlot={
              // The served name stands as the value itself (plain text: the row's dim state, its
              // font and its ellipsis are the cell's); the count of the further names follows.
              <>
                {model.served}
                {model.extra.length === 0 ? null : (
                  <span className="ml-1.5 font-normal text-fg-3 tabular-nums" data-connect-model-more>
                    {t('home.connect.modelMore', { count: format.number(model.extra.length) })}
                  </span>
                )}
              </>
            }
          />
        )}
        {keyNotRequired ? (
          <SentenceRow label={t('home.connect.key')}>{t('home.connect.keyNotRequired')}</SentenceRow>
        ) : (
          <TokenField
            label={t('home.connect.key')}
            mask={MASK_BULLET.repeat(MASK_LENGTH)}
            onReveal={async () => (await api.token.reveal()).value}
            onCopy={() => api.token.copy()}
            showLabel={t('home.connect.showKey')}
            hideLabel={t('home.connect.hideKey')}
            copyLabel={t('home.connect.copyKey')}
            copiedLabel={copied}
          />
        )}
      </div>
      {wait === null ? null : <Wait kind={wait} />}
      {children}
    </Card>
  );
}
