import { describe, expect, it } from 'vitest';

import { lookAgain, serviceOf } from '../useLocate';

// A look that the library held back for the background service (`waiting`) runs again when what the
// window knows about the service changes: this is the rule, and the Playwright spec `adopt-waiting.spec.ts`
// plays it in the dialog.

describe('what the window knows about the service', () => {
  it('changes with the connection and with the first dashboard, and not with every dashboard', () => {
    const none = serviceOf({ connection: 'unknown', dashboard: null });
    expect(serviceOf({ connection: 'gone', dashboard: null })).not.toBe(none);
    expect(serviceOf({ connection: 'connected', dashboard: null })).not.toBe(serviceOf({ connection: 'connected', dashboard: { models: [] } as never }));
    // Two polls are one state: the dashboard is new each time, the word is not.
    expect(serviceOf({ connection: 'connected', dashboard: { n: 1 } as never })).toBe(serviceOf({ connection: 'connected', dashboard: { n: 2 } as never }));
  });
});

describe('a look held back for the service', () => {
  it('is due again when the service is known differently than when it was asked, and only then', () => {
    const asked = serviceOf({ connection: 'unknown', dashboard: null });
    expect(lookAgain(asked, asked)).toBe(false);
    expect(lookAgain(asked, serviceOf({ connection: 'gone', dashboard: null }))).toBe(true);
    expect(lookAgain(asked, serviceOf({ connection: 'connected', dashboard: { n: 1 } as never }))).toBe(true);
  });

  it('is never due for a look that was not held back', () => {
    expect(lookAgain(null, serviceOf({ connection: 'gone', dashboard: null }))).toBe(false);
  });

  it('is not due again once it was asked again at the new state, so a service that stays unsettled cannot loop', () => {
    const settled = serviceOf({ connection: 'connected', dashboard: null });
    // The repeat records the state it was asked at; the same state asks nothing.
    expect(lookAgain(settled, settled)).toBe(false);
  });
});
