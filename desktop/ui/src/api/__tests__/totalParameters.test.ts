import { describe, expect, it } from 'vitest';

import { ModelRowSchema, UiPrefsSchema } from '../schemas';

// The two words of the wire that Task MS1 added: a row's `total_parameters_b`, which the daemon
// leaves out when the file states no size, and the two speed orders of the saved sort.

describe('total_parameters_b of a model row', () => {
  it('is the number the daemon served, and null where the daemon left the key out or sent null', () => {
    expect(ModelRowSchema.parse({ key: 'swift', total_parameters_b: 176.94389952 }).total_parameters_b).toBe(176.94389952);
    expect(ModelRowSchema.parse({ key: 'swift', total_parameters_b: 27 }).total_parameters_b).toBe(27);
    expect(ModelRowSchema.parse({ key: 'swarm' }).total_parameters_b).toBeNull();
    expect(ModelRowSchema.parse({ key: 'swarm', total_parameters_b: null }).total_parameters_b).toBeNull();
  });

  it('is a number: a word is an error, as for every other figure of the row', () => {
    expect(() => ModelRowSchema.parse({ key: 'swift', total_parameters_b: '27B' })).toThrow();
  });
});

describe('the saved sort order', () => {
  it('keeps the two speed orders', () => {
    expect(UiPrefsSchema.parse({ models_sort: 'decode' }).models_sort).toBe('decode');
    expect(UiPrefsSchema.parse({ models_sort: 'prompt' }).models_sort).toBe('prompt');
  });

  it('reads a word this build does not know as the default of a new install', () => {
    expect(UiPrefsSchema.parse({ models_sort: 'speed' }).models_sort).toBe('recommended');
    expect(UiPrefsSchema.parse({}).models_sort).toBe('recommended');
  });
});
