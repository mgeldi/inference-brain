// The two cards that stand in for the speed card when there is nothing to measure: the invitation
// to set up a first model, and the quiet note while the background service does not answer.
import { PlugZap, Rocket } from 'lucide-react';
import { useNavigate } from 'react-router';

import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { EmptyState } from '../../components/ui/EmptyState';
import { MODELS, WIZARD } from '../../app/routes';
import { useI18n } from '../../i18n/react';

/** Nothing is set up: setup is the next step, the model list the other. */
export function SetupCard() {
  const { t } = useI18n();
  const navigate = useNavigate();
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
