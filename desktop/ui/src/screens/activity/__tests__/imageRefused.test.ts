import { describe, expect, it } from 'vitest';

import { listedForPerson, titleOf, wordsOf } from '../../../app/eventWords';
import { createI18n } from '../../../i18n';

// The public port refuses an image for a model that runs with images off, and says so as an event
// (`gateway_image_refused`): Home's "Recent" card and Activity read it through the shared table.

describe('the refusal of an image, as an event', () => {
  it('is a warning row that names the model, listed for a person', () => {
    const words = wordsOf('gateway_image_refused');
    expect(words).toMatchObject({ icon: 'warn', model: true });
    expect(words?.quiet).toBeUndefined();
    expect(listedForPerson('gateway_image_refused', 'warn')).toBe(true);
  });

  it('reads in both languages with the model filled in', () => {
    const words = wordsOf('gateway_image_refused');
    if (words === undefined) throw new Error('the table has words for it');
    expect(titleOf(words, createI18n('en'), 'aster-35b-a3b')).toBe('aster-35b-a3b was sent an image it does not read');
    expect(titleOf(words, createI18n('de'), 'aster-35b-a3b')).toBe('aster-35b-a3b hat ein Bild erhalten, das es nicht liest');
  });
});
