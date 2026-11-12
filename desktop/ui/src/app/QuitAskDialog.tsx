// The question before a Quit that would end a setup (WIN-124). The one-button setup downloads and checks
// in the app's own process, and the setup page promises that closing the window stops nothing; a Quit
// does stop it. The tray's Quit asks here (the shell shows the window and sends `quit-ask`), and so does
// the window's own Quit while a setup runs. "Quit anyway" is the window's ordinary Quit.
import { Button } from '../components/ui/Button';
import { Dialog, DialogContent, DialogFooter } from '../components/ui/Dialog';
import { useI18n } from '../i18n/react';
import { bytesText } from '../screens/models/words';
import { useApi, useAppState, useStore } from './AppContext';

export function QuitAskDialog() {
  const i18n = useI18n();
  const { t } = i18n;
  const api = useApi();
  const store = useStore();
  const asked = useAppState((state) => state.quitAsk);
  const keep = (): void => {
    store.dispatch({ kind: 'quit-ask-done' });
  };
  const body =
    asked === null
      ? ''
      : asked.totalBytes === null || asked.totalBytes <= 0
        ? t('quit.ask.bodyNoTotal', { model: asked.label })
        : t('quit.ask.body', { model: asked.label, done: bytesText(asked.downloadedBytes, i18n), total: bytesText(asked.totalBytes, i18n) });
  return (
    <Dialog
      open={asked !== null}
      onOpenChange={(open) => {
        if (!open) keep();
      }}
    >
      <DialogContent title={t('quit.ask.title')} description={body}>
        <div className="h-5" aria-hidden="true" />
        <DialogFooter>
          <Button variant="secondary" onClick={keep}>
            {t('quit.ask.keep')}
          </Button>
          <Button
            variant="danger"
            onClick={() => {
              keep();
              void api.shell.quit();
            }}
          >
            {t('quit.ask.quit')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
