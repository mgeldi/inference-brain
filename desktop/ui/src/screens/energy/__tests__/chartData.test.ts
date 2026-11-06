import { describe, expect, it } from 'vitest';

import type { EnergyBucket, EnergyHistory } from '../../../api/energy';
import { begun, frameValues, highest, valueOf } from '../chartData';

function bucket(start: number, patch: Partial<EnergyBucket> = {}): EnergyBucket {
  return {
    start_ms: start,
    end_ms: start + 100,
    cpu_wh: 1000,
    gpu_wh: 3000,
    total_wh: 4000,
    cpu_cost: 0.3,
    gpu_cost: 0.9,
    total_cost: 1.2,
    cpu_mean_w: null,
    gpu_mean_w: null,
    total_mean_w: null,
    cpu_peak_w: null,
    gpu_peak_w: null,
    total_peak_w: null,
    recorded_s: 1,
    cpu_s: 1,
    gpu_s: 1,
    ...patch,
  };
}

const history = { buckets: [bucket(100), bucket(200, { total_cost: null, total_wh: null, cpu_wh: null, gpu_wh: null }), bucket(300, { total_cost: 0 })] } as unknown as EnergyHistory;

describe('what the bar chart draws', () => {
  it('is the daemon\'s cost, or its watt hours in kWh, of the chosen part', () => {
    expect(valueOf(bucket(0), 'total', 'cost')).toBe(1.2);
    expect(valueOf(bucket(0), 'cpu', 'cost')).toBe(0.3);
    expect(valueOf(bucket(0), 'gpu', 'energy')).toBe(3);
    expect(valueOf(bucket(0, { gpu_wh: null }), 'gpu', 'energy')).toBeNull();
    expect(valueOf(bucket(0, { total_cost: null }), 'total', 'cost')).toBeNull();
  });

  it('lays the buckets on the frame of the period: a day that has not begun, and a day with nothing, are empty slots', () => {
    const values = frameValues(history, [100, 200, 300, 400, 500], 'total', 'cost');

    expect(values).toEqual([1.2, null, 0, null, null]);
    expect(begun([100, 200, 300, 400, 500], 350)).toBe(3);
  });

  it('finds the highest bucket, and none when nothing was measured', () => {
    expect(highest([0.2, null, 0.8, 0])).toBe(2);
    expect(highest([null, null])).toBeNull();
    expect(highest([0, 0])).toBe(0);
    expect(highest([])).toBeNull();
  });
});
