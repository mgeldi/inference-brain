import { describe, expect, it } from 'vitest';

import type { Connection } from '../../../app/store';
import { createI18n } from '../../../i18n';
import { stopAction, stopOffered } from '../stopService';

// "Stop the service" in Settings → Connection: the action the dialog sends and when the button can be pressed.

describe('the action the dialog sends', () => {
  it('is the daemon\'s shutdown, and nothing else', () => {
    expect(stopAction()).toEqual({ action: 'control', command: { action: 'shutdown' } });
  });
});

describe('when there is a service to stop', () => {
  it.each<Connection>(['connected', 'lost', 'unknown'])('is offered while the connection is %s', (state) => {
    expect(stopOffered(state)).toBe(true);
  });

  it('is not offered once the daemon is gone', () => {
    expect(stopOffered('gone')).toBe(false);
  });
});

describe('the words of the row', () => {
  it('say the same in both languages and address nobody in German', () => {
    const en = createI18n('en');
    const de = createI18n('de');
    for (const key of ['settings.connection.stop.hint', 'settings.connection.stop.dialogBody'] as const) {
      expect(en.t(key), key).not.toBe(de.t(key));
    }
    expect(de.t('settings.connection.stop.hint')).toBe(
      'Beendet den Hintergrunddienst und alle Modelle, die er ausführt. Das Fenster bleibt offen; neu starten lässt er sich hier oder beim nächsten Öffnen der App.',
    );
    expect(en.t('settings.connection.stop.hint')).toBe(
      'Stops the background service and every model it runs. The window stays open; start it again from here or by opening the app.',
    );
    expect([en.t('settings.connection.stop.dialogTitle'), de.t('settings.connection.stop.dialogTitle')]).toEqual(['Stop the service?', 'Dienst beenden?']);
  });
});
