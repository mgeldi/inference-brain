// The window while Inference Brain quits: stopping the daemon can take minutes (design-system.md and
// the shell's quit bound). The person sees that it is working, for how long, and has one way out:
// stop everything now. It says that a model's memory is being saved only when the shell says the
// stop has one to save (a model runs on a backend that can save its state); every other stop is
// told as the plain stop it is, and the force hint does not warn of a loss there is nothing to
// lose to.
import { Button } from '../components/ui/Button';
import { Dialog, DialogBody, DialogContent, DialogFooter } from '../components/ui/Dialog';
import { StateGlyph } from '../components/state/StateGlyph';
import { useI18n } from '../i18n/react';
import { useApi, useAppState } from './AppContext';

const SECOND_MS = 1000;

/** The "Stopping" state of the window; nothing while no quit is running. */
export function StoppingOverlay() {
  const { t, format } = useI18n();
  const api = useApi();
  const quit = useAppState((state) => state.quit);
  const saves = quit?.savesState ?? false;
  return (
    <Dialog open={quit !== null}>
      <DialogContent
        title={t('quit.title')}
        description={t(saves ? 'quit.body' : 'quit.bodyPlain')}
        icon={<StateGlyph name="loading" size={20} />}
      >
        <DialogBody>
          <p role="timer" aria-live="off" className="m-0 text-fg-2 tabular-nums">
            {t('quit.elapsed', { time: format.duration((quit?.elapsedS ?? 0) * SECOND_MS) })}
          </p>
        </DialogBody>
        <DialogFooter summary={t(saves ? 'quit.forceHint' : 'quit.forceHintPlain')}>
          <Button
            variant="danger"
            onClick={() => {
              void api.shell.forceQuit();
            }}
          >
            {t('quit.force')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
