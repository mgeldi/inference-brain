// The decision before anything is installed: which version, how big, from where, what it needs.
// The version is the one this release pins and has tried, looked up now with `find_install_plan`;
// a newer one that was not tried is shown as that, with the way back. The download names its host
// (or the Python package index) in the footer, so that the one network call a person can start here
// is never a surprise. Nothing happens until "Install" is pressed.
import { TriangleAlert } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';

import type { InstallPlan } from '../../api';
import type { NewerVersion } from '../../api/engines';
import { Button } from '../../components/ui/Button';
import { Dialog, DialogBody, DialogClose, DialogContent, DialogFooter } from '../../components/ui/Dialog';
import { FieldMessage } from '../../components/ui/Field';
import { Icon } from '../../components/ui/Icon';
import { Skeleton } from '../../components/ui/Skeleton';
import { StateGlyph } from '../../components/state/StateGlyph';
import { useI18n } from '../../i18n/react';
import type { I18n } from '../../i18n';
import { isLargeDownload } from '../../lib/download';
import type { PlanResult } from './control';
import type { Fault } from './faults';
import { sourceOf } from './plan';
import { buildKindName, noteWords, planBuildWords } from './words';

export type Intent = 'install' | 'update' | 'repair' | 'switch';

export interface PlanRequest {
  readonly intent: Intent;
  readonly backend: string;
  /** The shown name of the engine. */
  readonly engine: string;
  /** The row the install belongs to, and where the focus returns to. */
  readonly rowKey: string;
  /** A newer version that was not tried, with the plan the daemon found for it. */
  readonly offer: NewerVersion | null;
  /** The version the build has now, for an update. */
  readonly current: string | null;
  /** The registration the install updates, for a build row; `null` for an engine that is not there. */
  readonly runtime: string | null;
  /** The build to switch to, for a switch: the plan is looked up for exactly this one. */
  readonly switchTo?: { readonly kind: 'cpu' | 'vulkan' | 'cuda' | 'rocm' | 'unknown'; readonly variant: string };
}

type Phase =
  | { readonly kind: 'finding' }
  | { readonly kind: 'ready'; readonly plan: InstallPlan }
  | { readonly kind: 'failed'; readonly words: string; readonly fault: Fault | null };

interface PlanDialogProps {
  readonly request: PlanRequest;
  readonly find: (backend: string, variant?: string) => Promise<PlanResult>;
  readonly onConfirm: (plan: InstallPlan, request: PlanRequest) => void;
  readonly onAdopt: (backend: string) => void;
  readonly onClose: () => void;
  readonly onCloseAutoFocus: (event: Event) => void;
}

function Fact({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <div className="grid grid-cols-[96px_minmax(0,1fr)] gap-3 border-t border-line py-2.5 first:border-t-0 first:pt-0">
      <dt className="text-fg-2">{label}</dt>
      <dd className="m-0 min-w-0 text-fg [overflow-wrap:anywhere]">{children}</dd>
    </div>
  );
}

function sourceWords(plan: InstallPlan, i18n: I18n): string {
  const source = sourceOf(plan);
  if (source.kind === 'download' || source.kind === 'build') return source.host ?? i18n.t('engines.plan.downloadUnknown');
  return source.kind === 'python' ? i18n.t('engines.plan.sourcePypi') : '';
}

function contactsWords(plan: InstallPlan, i18n: I18n): string {
  const source = sourceOf(plan);
  if ((source.kind === 'download' || source.kind === 'build') && source.host !== null) return i18n.t('engines.plan.contacts', { host: source.host });
  return source.kind === 'python' ? i18n.t('engines.plan.contactsPypi') : '';
}

function Ready({ plan, request, i18n }: { readonly plan: InstallPlan; readonly request: PlanRequest; readonly i18n: I18n }) {
  const { t, format } = i18n;
  const tested = request.offer === null;
  const source = sourceWords(plan, i18n);
  const verdict = ` · ${tested ? t('engines.plan.testedWord') : t('engines.plan.untestedWord')}`;
  const build = plan.build ?? null;
  return (
    <>
      <p className="m-0 text-fg-2">{t(sourceOf(plan).kind === 'build' ? 'engines.plan.introBuild' : 'engines.plan.intro')}</p>
      <dl className="m-0">
        {build === null ? null : (
          <Fact label={t('engines.planBuild.label')}>
            <span data-plan-build={build.kind}>{planBuildWords(i18n, build)}</span>
          </Fact>
        )}
        <Fact label={t('engines.plan.version')}>
          <span className="font-mono text-code tabular-nums">{plan.version}</span>
          <span className="text-fg-2">{verdict}</span>
        </Fact>
        <Fact label={t('engines.plan.download')}>
          {plan.known_download_bytes === null ? (
            <span className="text-fg-2">{t('engines.plan.downloadUnknown')}</span>
          ) : (
            <span className="tabular-nums">{format.bytes(plan.known_download_bytes)}</span>
          )}
        </Fact>
        {source === '' ? null : <Fact label={t('engines.plan.from')}>{source}</Fact>}
        {plan.requirements.length === 0 ? null : (
          <Fact label={t('engines.plan.needs')}>
            <span className="grid gap-1 text-xs/[18px] text-fg-2">
              {plan.requirements.map((need) => (
                <span key={need}>{noteWords(i18n, need)}</span>
              ))}
            </span>
          </Fact>
        )}
      </dl>
      {plan.known_download_bytes !== null && isLargeDownload(plan.known_download_bytes) ? <p className="m-0 text-xs text-fg-3">{t('engines.plan.startsOver')}</p> : null}
      {tested ? (
        request.intent === 'update' ? (
          <p className="m-0 text-xs text-fg-3">{t('engines.plan.keepsPrevious')}</p>
        ) : request.intent === 'switch' ? (
          <p className="m-0 text-xs text-fg-3">{t('engines.compute.switchHint')}</p>
        ) : null
      ) : (
        <FieldMessage tone="warn">{t('engines.plan.offerWarn')}</FieldMessage>
      )}
    </>
  );
}

function titleOf(request: PlanRequest, plan: InstallPlan | null, i18n: I18n): string {
  const { t } = i18n;
  // What an offer names is what the person is asked about (a newer Control beside an engine that did
  // not move names the Control), so the offer's own words stand over the version of its plan.
  const version = request.offer?.version ?? plan?.version ?? '';
  if (request.intent === 'repair') return t('engines.plan.repairTitle', { engine: request.engine });
  if (request.intent === 'switch' && request.switchTo !== undefined) {
    return t('engines.plan.switchTitle', { engine: request.engine, build: buildKindName(i18n, request.switchTo.kind) });
  }
  if (request.intent === 'update' && version !== '') return t('engines.plan.updateTitle', { engine: request.engine, version });
  return version === '' ? t('engines.panel.setUp', { engine: request.engine }) : t('engines.plan.installTitle', { engine: request.engine, version });
}

export function PlanDialog({ request, find, onConfirm, onAdopt, onClose, onCloseAutoFocus }: PlanDialogProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const [phase, setPhase] = useState<Phase>(request.offer === null ? { kind: 'finding' } : { kind: 'ready', plan: request.offer.plan });
  useEffect(() => {
    if (request.offer !== null) return undefined;
    let current = true;
    void find(request.backend, request.switchTo?.variant).then((found) => {
      if (current) setPhase(found.ok ? { kind: 'ready', plan: found.plan } : { kind: 'failed', words: found.words, fault: found.fault });
    });
    return () => {
      current = false;
    };
  }, [find, request]);

  const plan = phase.kind === 'ready' ? phase.plan : null;
  const incompatible = phase.kind === 'failed' && phase.fault?.code === 'basalt_gpu_incompatible';
  const failureTitle = incompatible ? t('engines.status.incompatible') : t('engines.plan.noPlanTitle');
  const confirmWords =
    request.intent === 'update'
      ? t('engines.plan.confirmUpdate')
      : request.intent === 'repair'
        ? t('engines.plan.confirmRepair')
        : request.intent === 'switch'
          ? t('engines.plan.confirmSwitch')
          : t('engines.plan.confirmInstall');
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent
        title={phase.kind === 'failed' ? failureTitle : titleOf(request, plan, i18n)}
        closeLabel={t('engines.plan.close')}
        onCloseAutoFocus={onCloseAutoFocus}
        icon={phase.kind === 'failed' ? <Icon icon={TriangleAlert} className="text-warn" /> : undefined}
      >
        <DialogBody aria-busy={phase.kind === 'finding' ? true : undefined}>
          {phase.kind === 'finding' ? (
            <div className="grid gap-3">
              <p className="m-0 flex items-center gap-2 text-fg-2">
                <StateGlyph name="loading" color="quiet" />
                {t('engines.plan.finding')}
              </p>
              <Skeleton className="h-4 w-2/3" />
              <Skeleton className="h-4 w-1/2" />
            </div>
          ) : phase.kind === 'failed' ? (
            <p className="m-0 text-fg-2">
              {phase.fault !== null ? i18n.dynamic(phase.fault.key, phase.fault.values) : phase.words === '' ? t('engines.plan.unreadable') : phase.words}
            </p>
          ) : (
            <Ready plan={phase.plan} request={request} i18n={i18n} />
          )}
        </DialogBody>
        <DialogFooter summary={plan === null ? undefined : contactsWords(plan, i18n)}>
          <DialogClose asChild>
            <Button variant="ghost">{incompatible ? t('engines.plan.close') : t('engines.plan.cancel')}</Button>
          </DialogClose>
          {phase.kind === 'failed' ? !incompatible && (
            <Button
              variant="secondary"
              onClick={() => {
                onAdopt(request.backend);
              }}
            >
              {t('engines.plan.adoptInstead')}
            </Button>
          ) : (
            <Button
              variant="primary"
              disabled={plan === null}
              onClick={() => {
                if (plan !== null) onConfirm(plan, request);
              }}
            >
              {confirmWords}
            </Button>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
