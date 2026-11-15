import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';

import { I18nProvider } from '../../../i18n/react';
import { offBecause, StepShell, type Primary } from '../StepShell';
import type { StepId } from '../steps';

// On the recommendation the way is one step long: the three by-hand steps are dashed and say so,
// and there is no "Step 2 of 7". Every other step keeps its counter and its hints.

function html(step: StepId, marker?: StepId): string {
  return renderToStaticMarkup(
    <I18nProvider language="en">
      <StepShell step={step} {...(marker === undefined ? {} : { marker })} onGo={() => undefined} onBack={() => undefined} primary={{ label: 'Go', onClick: () => undefined }}>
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

  it('marks "Load" while a one-button setup runs, with the by-hand steps still optional and not done (WIN-165)', () => {
    const page = html('recommend', 'load');
    expect(page.match(/aria-current="step"/g)).toHaveLength(1);
    expect(page).toMatch(/aria-current="step"[^>]*>(?:(?!<\/li>).)*Load/s);
    expect(page.match(/border-dashed/g)).toHaveLength(3);
    // "Check" and "Recommendation" are done; the three by-hand steps are not.
    expect(page.match(/>finished</g)).toHaveLength(2);
  });

  it('keeps the counter and the plain hints on the other steps', () => {
    const page = html('engine');
    expect(page).not.toContain('border-dashed');
    expect(page).toContain('Step 3 of 7');
  });
});

// S1: a disabled primary always carries its reason, and the reason is shown at every width (it was
// `display: none` below 960 px, where "First choose a model" was hidden, 2026-11-14).
describe('the reason of an off primary', () => {
  const page = (primary: Primary): string =>
    renderToStaticMarkup(
      <I18nProvider language="en">
        <StepShell step="model" onGo={() => undefined} onBack={() => undefined} primary={primary}>
          <div />
        </StepShell>
      </I18nProvider>,
    );

  it('is said beside the button at every width and names it', () => {
    const out = page({ label: 'Take', onClick: () => undefined, ...offBecause('First choose a model') });
    expect(out).toContain('First choose a model');
    expect(out).toContain('aria-describedby="wizard-reason"');
    expect(out).not.toMatch(/id="wizard-reason"[^>]*max-\[959px\]:hidden/);
    expect(out).toMatch(/<button[^>]*disabled=""[^>]*aria-describedby="wizard-reason"|<button[^>]*aria-describedby="wizard-reason"[^>]*disabled=""/);
  });

  it('cannot be off without one, by its type', () => {
    // @ts-expect-error -- an off primary needs its reason
    const off: Primary = { label: 'Take', onClick: () => undefined, disabled: true };
    expect(off.disabled).toBe(true);
    expect(offBecause(null)).toEqual({});
  });
});
