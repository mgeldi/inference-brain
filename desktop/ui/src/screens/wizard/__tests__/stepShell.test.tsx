import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { I18nProvider } from '../../../i18n/react';
import { StepShell } from '../StepShell';
import type { StepId } from '../steps';

// On the recommendation the way is one step long: the three by-hand steps are dashed and say so,
// and there is no "Step 2 of 7". Every other step keeps its counter and its hints.

function html(step: StepId): string {
  return renderToStaticMarkup(
    <I18nProvider language="en">
      <StepShell step={step} onGo={() => undefined} onBack={() => undefined} primary={{ label: 'Go', onClick: () => undefined }}>
        <div />
      </StepShell>
    </I18nProvider>,
  );
}

describe('the step list and the bar of the wizard', () => {
  it('marks the by-hand steps as optional on the recommendation and drops the counter', () => {
    const page = html('recommend');
    expect(page.match(/border-dashed/g)).toHaveLength(3);
    expect(page.match(/Only with ‘Choose manually’/g)).toHaveLength(3);
    expect(page).not.toContain('Step 2 of 7');
  });

  it('keeps the counter and the plain hints on the other steps', () => {
    const page = html('engine');
    expect(page).not.toContain('border-dashed');
    expect(page).toContain('Step 3 of 7');
  });
});
