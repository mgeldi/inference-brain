// The two cards that stand in for the speed card when there is nothing to measure: the invitation
// to set up a first model, and the quiet note while the background service does not answer.
import { PlugZap, Rocket } from 'lucide-react';
import { useNavigate } from 'react-router';

import type { JobSnapshot } from '../../api';
import { useApi } from '../../app/AppContext';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { EmptyState } from '../../components/ui/EmptyState';
import { MODELS, WIZARD } from '../../app/routes';
import { useI18n } from '../../i18n/react';
import { HubDownloads, setupDownloadsOf } from '../models/HubDownloads';

/**
 * Nothing is set up: setup is the next step, the model list the other. While a setup runs it says so,
 * with the line the Models screen shows for it: the progress, the way to the wizard and the cancel.
 */
export function SetupCard({ jobs }: { readonly jobs: readonly JobSnapshot[] }) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const api = useApi();
  const running = setupDownloadsOf(jobs);
  if (running.length > 0) {
    return (
      <Card aria-label={t('home.setup.runningTitle')}>
        <EmptyState className="min-h-[160px]" icon={Rocket} title={t('home.setup.runningTitle')} description={t('home.setup.runningBody')} />
        <div className="px-4">
          <HubDownloads
            downloads={running}
            onCancel={(job) => {
              void api.cancelJob(job.id).catch(() => undefined);
            }}
          />
        </div>
      </Card>
    );
  }
  return (
    <Card aria-label={t('home.setup.title')}>
      <EmptyState
        icon={Rocket}
        title={t('home.setup.title')}
        description={t('home.setup.body')}
        actions={
          <>
            <Button
              variant="primary"
              size="lg"
              onClick={() => {
                void navigate(WIZARD.path);
              }}
            >
              {t('home.setup.start')}
            </Button>
            <Button
              variant="ghost"
              size="lg"
              onClick={() => {
                void navigate(MODELS.path);
              }}
            >
              {t('home.setup.models')}
            </Button>
          </>
        }
      />
    </Card>
  );
}

/**
 * A setup runs while a model is already set up (WIN-166): Home says so with the line the Models
 * screen shows for it — the progress, the way back to the wizard and the cancel. Nothing while none runs.
 */
export function RunningSetupCard({ jobs }: { readonly jobs: readonly JobSnapshot[] }) {
  const { t } = useI18n();
  const api = useApi();
  const running = setupDownloadsOf(jobs);
  if (running.length === 0) return null;
  return (
    <Card aria-label={t('home.setup.runningTitle')}>
      <div className="grid gap-2 px-4 pt-4">
        <h2 className="m-0 text-md leading-5 font-medium">{t('home.setup.runningTitle')}</h2>
        <HubDownloads
          downloads={running}
          onCancel={(job) => {
            void api.cancelJob(job.id).catch(() => undefined);
          }}
        />
      </div>
    </Card>
  );
}

/** The service does not answer: what will come back, and why nothing is shown now. */
export function GoneCard({ stoppedByUser }: { readonly stoppedByUser: boolean }) {
  const { t } = useI18n();
  return (
    <Card>
      <EmptyState
        icon={PlugZap}
        title={t(stoppedByUser ? 'home.gone.stoppedTitle' : 'home.gone.title')}
        description={t(stoppedByUser ? 'home.gone.stoppedBody' : 'home.gone.body')}
      />
    </Card>
  );
}
