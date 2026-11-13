// The API section: what a program can use to drive this PC. Two doors — the OpenAI-compatible
// address of the public port, with the key an app sends beside it, and the control socket with the
// handful of routes a tool on this PC needs. The Simple view is the address and the key; the routes,
// the routing word, the socket and the commands are Expert's. Every value on the page is the live one: the address and the
// mode of the port come from `GET /gateway` (`useGateway`), the socket and the catalog's routing
// word from the product snapshot (`paths.socket`, `catalog.settings`). The key itself never enters
// an example: the reveal door shows it for thirty seconds and Copy hands it to the shell, and every
// example writes the placeholder. The words of the routes, of the three routing words and of the
// model list are the reference's — `docs/control-api.md`, `docs/integrations/openai-clients.md` and
// the `gateway_routing` row of `docs/configuration.md` — and the commands are built in `apiExamples.ts`.
import { useApi, useAppState } from '../../../app/AppContext';
import type { ReactNode } from 'react';

import { CopyRow } from '../../../components/domain/CopyRow';
import { TokenField } from '../../../components/domain/TokenField';
import { Tag } from '../../../components/ui/Tag';
import { useI18n } from '../../../i18n/react';
import { copyText } from '../../../lib/copyText';
import { MASK_BULLET } from '../../../lib/symbols';
import {
  CONTROL_ROUTES,
  KEY_PLACEHOLDER,
  ROUTING_WORDS,
  chatExample,
  pythonExample,
  routingKey,
  routingOf,
  type RoutingWord,
  statusExample,
} from '../apiExamples';
import { SetRow, SetSection } from '../layout';
import { publicAddress } from '../model';
import { useGateway } from '../useAction';

/** The bullets standing for the key, as in the Connection section: the value is not known to the window. */
const KEY_MASK = MASK_BULLET.repeat(24);

/** One line of a list: the literal a caller reads, the body it carries, and the one sentence that says what it is for. */
function RouteLine({ name, body, purpose, mark }: { readonly name: string; readonly body?: string | null; readonly purpose: string; readonly mark?: string }) {
  return (
    <li data-current={mark === undefined ? undefined : 'true'} className="grid gap-0.5 py-2.5">
      <span className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
        <code className="font-mono text-code text-fg">{name}</code>
        {body === null || body === undefined ? null : <code className="font-mono text-code text-fg-3">{body}</code>}
        {mark === undefined ? null : <Tag>{mark}</Tag>}
      </span>
      <span className="max-w-[72ch] text-xs leading-[18px] text-fg-3">{purpose}</span>
    </li>
  );
}

/** The bordered list of lines a section sits in, with the hairline between them. */
function Lines({ children }: { readonly children: ReactNode }) {
  return <ul className="m-0 grid w-full list-none divide-y divide-line rounded-lg border border-line px-3">{children}</ul>;
}

export const API_ID = 'api';

export function Api() {
  const { t } = useI18n();
  const api = useApi();
  const gateway = useGateway();
  const settings = useAppState((state) => state.product?.catalog.settings ?? null);
  const socket = useAppState((state) => state.product?.paths.socket ?? null);
  const model = useAppState((state) => state.dashboard?.status.model ?? null);
  const windows = useAppState((state) => state.product?.hardware.os === 'windows');
  const copied = t('a11y.copied');
  const address = gateway === undefined || gateway === null ? null : publicAddress(gateway);
  const listening = gateway?.listening ?? true;
  const noKey = gateway?.auth === 'off';
  const routing = routingOf(settings ?? {});
  // The Simple view is the address and the key an app needs, in plain words; the routes, the routing
  // word, the socket and the commands are Expert's (WIN-257).
  const expert = useAppState((state) => state.prefs?.mode === 'expert');

  return (
    <SetSection id={API_ID} title={t('settings.api.title')} meta={t('settings.api.meta')}>
      <SetRow id="api-address" label={t('settings.api.address')} description={t('settings.api.addressHint')} stack>
        {address === null ? (
          <span className="text-fg-3">{gateway === null ? t('settings.common.unknown') : null}</span>
        ) : (
          <div className="grid w-full gap-1.5">
            <CopyRow value={address} copyLabel={t('settings.api.addressCopy')} copiedLabel={copied} onCopy={copyText} className="max-w-[34rem]" />
            {listening ? null : <span className="text-xs text-fg-3">{t('settings.api.notListening')}</span>}
          </div>
        )}
      </SetRow>
      {expert ? (
        <>
          <SetRow id="api-models" label={t('settings.api.modelsRoute')} description={t('settings.api.modelsHint')} />
          <SetRow id="api-chat" label={t('settings.api.chatRoute')} description={t('settings.api.chatHint')} />
        </>
      ) : null}
      <SetRow
        id="api-key"
        label={t('settings.api.key')}
        description={noKey ? t('settings.api.keyNotRequired') : t('settings.api.keyHint')}
        stack
      >
        {gateway === null ? (
          <span className="text-fg-3">{t('settings.common.unknown')}</span>
        ) : gateway === undefined || noKey ? null : (
          <TokenField
            compact
            label={t('settings.api.keyGroup')}
            mask={KEY_MASK}
            maskedLabel={t('settings.api.keyHidden')}
            showLabel={t('settings.api.keyShow')}
            hideLabel={t('settings.api.keyHide')}
            copyLabel={t('settings.api.keyCopy')}
            copiedLabel={copied}
            onReveal={async () => (await api.token.reveal()).value}
            onCopy={() => api.token.copy()}
          />
        )}
      </SetRow>
      {expert ? <ExpertRows routing={routing} socket={socket} address={address} model={model} windows={windows} /> : null}
    </SetSection>
  );
}

interface ExpertProps {
  readonly routing: RoutingWord;
  readonly socket: string | null;
  readonly address: string | null;
  readonly model: string | null;
  readonly windows: boolean;
}

/** The part of the section a program's author reads: the routing word, the socket, its routes and the commands. */
function ExpertRows({ routing, socket, address, model, windows }: ExpertProps) {
  const { t, dynamic } = useI18n();
  const copied = t('a11y.copied');
  return (
    <>
      <SetRow
        id="api-routing"
        label={t('settings.api.routing')}
        keyName="gateway_routing"
        description={t('settings.api.routingWhen')}
        stack
        after={
          <Lines>
            {ROUTING_WORDS.map((word) => (
              <RouteLine key={word} name={word} purpose={dynamic(routingKey(word))} mark={word === routing ? t('settings.api.routingThis') : undefined} />
            ))}
          </Lines>
        }
      />
      <SetRow id="api-socket" label={t('settings.api.socket')} description={t('settings.api.controlHint')} stack>
        {socket === null ? (
          <span className="text-fg-3">{t('settings.api.socketUnknown')}</span>
        ) : (
          <CopyRow value={socket} copyLabel={t('settings.api.socketCopy')} copiedLabel={copied} onCopy={copyText} code className="max-w-[46rem]" />
        )}
      </SetRow>
      <SetRow id="api-routes" label={t('settings.api.routes')} stack>
        <Lines>
          {CONTROL_ROUTES.map((route) => (
            <RouteLine key={route.name} name={route.name} body={route.body} purpose={dynamic(route.key)} />
          ))}
        </Lines>
      </SetRow>
      <SetRow id="api-examples" label={t('settings.api.examples')} description={t('settings.api.examplesHint', { key: KEY_PLACEHOLDER })} stack>
        <div className="grid w-full gap-3">
          {address === null ? null : (
            <div className="grid gap-1">
              <span className="text-xs font-medium text-fg-2">{t('settings.api.chatExample')}</span>
              <CopyRow value={chatExample(address, model, windows)} copyLabel={t('settings.api.exampleCopy')} copiedLabel={copied} onCopy={copyText} code />
            </div>
          )}
          {socket === null ? null : (
            <div className="grid gap-1">
              <span className="text-xs font-medium text-fg-2">{t('settings.api.statusExample')}</span>
              <CopyRow value={statusExample(socket, windows)} copyLabel={t('settings.api.exampleCopy')} copiedLabel={copied} onCopy={copyText} code />
            </div>
          )}
          {address === null ? null : (
            <div className="grid gap-1">
              <span className="text-xs font-medium text-fg-2">{t('settings.api.pythonExample')}</span>
              <CopyRow value={pythonExample(address, model)} copyLabel={t('settings.api.exampleCopy')} copiedLabel={copied} onCopy={copyText} code />
            </div>
          )}
        </div>
      </SetRow>
      <SetRow id="api-reference" label={t('settings.api.reference')} description={t('settings.api.referenceHint')} />
    </>
  );
}
