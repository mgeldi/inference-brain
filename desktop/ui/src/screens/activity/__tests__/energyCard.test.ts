import { describe, expect, it } from 'vitest';

import type { EnergyBucket, EnergyHistory } from '../../../api/energy';
import { createI18n } from '../../../i18n';
import type { TariffInForce } from '../../energy/tariff';
import { effectivePart, energyCardView, hasGaps, partsAvailable, reportedPart, sourceNote, type Part } from '../energyCardModel';
import type { RangeId } from '../series';

// Every state of the Energy card (design §5 and §6): total with a price, without one, one part
// chosen with partial coverage, a PC with no CPU, no GPU or no sensor, a price of 0, five minutes
// that cost tenths of a cent, a ledger that has only just begun. The card picks fields of the
// daemon's answer and formats them: no test here checks arithmetic, because the card does none.

const en = createI18n('en');
const de = createI18n('de');
const NBSP = ' ';

const TARIFF: TariffInForce = { per_kwh: 0.32, currency: 'EUR', since_ms: 0 };

function bucket(start: number, patch: Partial<EnergyBucket> = {}): EnergyBucket {
  return {
    start_ms: start,
    end_ms: start + 60_000,
    cpu_wh: 0.52,
    gpu_wh: 1.45,
    total_wh: 1.97,
    cpu_cost: 0.0002,
    gpu_cost: 0.0005,
    total_cost: 0.0007,
    cpu_mean_w: 31,
    gpu_mean_w: 87,
    total_mean_w: 118,
    cpu_peak_w: 64,
    gpu_peak_w: 177,
    total_peak_w: 241,
    recorded_s: 60,
    cpu_s: 60,
    gpu_s: 60,
    ...patch,
  };
}

function history(patch: Partial<EnergyHistory> = {}): EnergyHistory {
  return {
    from_ms: 0,
    to_ms: 3_600_000,
    step: '1m',
    now_ms: 3_600_000,
    sources: { cpu: 'hwmon', gpu: 'counter' },
    currency: 'EUR',
    prices: [{ from_ms: 0, per_kwh: 0.32 }],
    totals: {
      cpu_wh: 31,
      gpu_wh: 87,
      total_wh: 118,
      cpu_cost: 0.01,
      gpu_cost: 0.0278,
      total_cost: 0.0378,
      cpu_mean_w: 31,
      gpu_mean_w: 87,
      total_mean_w: 118,
      cpu_peak_w: 64,
      gpu_peak_w: 177,
      total_peak_w: 241,
      recorded_s: 3600,
      cpu_s: 3600,
      gpu_s: 3600,
      span_s: 3600,
    },
    buckets: [bucket(0), bucket(60_000), bucket(120_000)],
    owners: [],
    ...patch,
  };
}

function view(state: EnergyHistory, part: Part = 'total', tariff: TariffInForce | null = TARIFF, i18n = en, range: RangeId = 'h1') {
  return energyCardView(state, part, tariff, range, i18n);
}

describe('the Total view with a price (the default)', () => {
  const total = view(history());

  it('is the cost first, as an estimate, with the energy and the split under it', () => {
    expect(total.hero).toEqual({ kind: 'cost', text: '€0.04' });
    expect(total.estimate).toBe(true);
    expect(total.over).toBe('in the last 1 h');
    expect(total.kwh).toBe(`0.118${NBSP}kWh`);
    expect(total.detail).toBe(`CPU 0.031${NBSP}kWh · GPU 0.087${NBSP}kWh`);
  });

  it('has the daemon\'s mean and peak of the total, and the watts of every bucket for the line', () => {
    expect([total.meanW, total.peakW]).toEqual([118, 241]);
    expect(total.values).toEqual([118, 118, 118]);
    expect(total.times).toEqual([0, 60_000, 120_000]);
    expect(total.summary).toBe('Power, CPU and GPU together, in the last 1 h: mean 118 watts, peak 241 watts');
    expect(total.legend).toBe('activity.energy.legend.total');
    expect(total.notes).toEqual([]);
    expect(total.gaps).toBe(false);
    expect(total.empty).toBe(false);
  });

  it('reads the same in German, with the German comma and currency', () => {
    const german = view(history(), 'total', TARIFF, de);

    expect(german.hero).toEqual({ kind: 'cost', text: `0,04${NBSP}€` });
    expect(german.over).toBe('in der letzten Stunde');
    expect(german.summary).toBe('Leistung, CPU und GPU zusammen, in der letzten Stunde: Mittel 118 Watt, Spitze 241 Watt');
    expect(view(history(), 'cpu', TARIFF, de, 'm5').over).toBe('CPU, in den letzten 5 Min.');
    expect(view(history(), 'gpu', TARIFF, de, 'd1').over).toBe('GPU, in den letzten 24 Std.');
    expect(german.detail).toBe(`CPU 0,031${NBSP}kWh · GPU 0,087${NBSP}kWh`);
  });
});

describe('without a price', () => {
  it('is the energy as the hero, no Estimate label, one quiet sentence', () => {
    const state = history({ currency: null, prices: [] });
    const bare = view(state, 'total', null);

    expect(bare.hero).toEqual({ kind: 'kwh', text: `0.118${NBSP}kWh` });
    expect(bare.estimate).toBe(false);
    expect(bare.kwh).toBeNull();
    expect(bare.detail).toBe(`CPU 0.031${NBSP}kWh · GPU 0.087${NBSP}kWh`);
    expect(bare.notes).toEqual(['activity.energy.noPrice']);
  });
});

describe('one part chosen, and partial coverage', () => {
  const partial = history({ totals: { ...history().totals, cpu_s: 2460 } });

  it('says the part in the line, shows its cost and how much of the hour was measured', () => {
    const cpu = view(partial, 'cpu');

    expect(cpu.hero).toEqual({ kind: 'cost', text: '€0.01' });
    expect(cpu.over).toBe('CPU, in the last 1 h');
    expect(cpu.kwh).toBe(`0.031${NBSP}kWh`);
    expect(cpu.detail).toBe(`Measured 41${NBSP}min of 1${NBSP}h`);
    expect([cpu.meanW, cpu.peakW]).toEqual([31, 64]);
    expect(cpu.legend).toBe('activity.energy.legend.cpu');
    expect(cpu.summary).toBe('Power, CPU, in the last 1 h: mean 31 watts, peak 64 watts');
  });

  it('says nothing about coverage for a part that was measured through the whole range', () => {
    expect(view(partial, 'gpu').detail).toBeNull();
  });

  it('names a stretch with nothing measured inside the data as a gap, and not the silence at its ends', () => {
    expect(hasGaps([null, 5, 6, null])).toBe(false);
    expect(hasGaps([5, null, 6])).toBe(true);
    expect(hasGaps([null, null])).toBe(false);
    expect(hasGaps([])).toBe(false);
    const holes = history({ buckets: [bucket(0), bucket(60_000, { cpu_mean_w: null, cpu_wh: null }), bucket(120_000)] });
    expect(view(holes, 'cpu').gaps).toBe(true);
    expect(view(holes, 'gpu').gaps).toBe(false);
  });
});

describe('a PC that reports less', () => {
  it('without a CPU source the total is the GPU alone, in words, and the CPU cannot be chosen', () => {
    const nocpu = history({
      sources: { cpu: null, gpu: 'counter' },
      totals: { ...history().totals, cpu_wh: null, cpu_cost: null, cpu_mean_w: null, cpu_peak_w: null, cpu_s: 0, total_wh: 87, total_cost: 0.0278, total_mean_w: 87, total_peak_w: 177 },
    });
    const total = view(nocpu);

    expect(total.hero).toEqual({ kind: 'cost', text: '€0.03' });
    expect(total.kwh).toBe(`0.087${NBSP}kWh`);
    expect(total.detail).toBe('GPU only');
    expect(total.notes).toEqual(['activity.energy.noCpu']);
    // the total is the GPU alone, and the legend and the summary say so
    expect(total.legend).toBe('activity.energy.legend.gpu');
    expect(total.summary).toBe('Power, GPU, in the last 1 h: mean 87 watts, peak 177 watts');
    expect(reportedPart('total', nocpu.sources)).toBe('gpu');
    expect(reportedPart('total', history().sources)).toBe('total');
    expect(reportedPart('cpu', nocpu.sources)).toBe('cpu');
    expect(sourceNote(nocpu.sources, 'cpu')).toBeNull();
    expect(sourceNote(nocpu.sources, 'total')).toBe('activity.energy.noCpu');
    expect(partsAvailable(nocpu.sources)).toEqual({ cpu: false, gpu: true });
    expect(effectivePart('cpu', partsAvailable(nocpu.sources))).toBe('total');
    expect(effectivePart('gpu', partsAvailable(nocpu.sources))).toBe('gpu');
  });

  it('without a GPU source the total is the CPU alone', () => {
    const nogpu = history({
      sources: { cpu: 'rapl', gpu: null },
      totals: { ...history().totals, gpu_wh: null, gpu_cost: null, gpu_mean_w: null, gpu_peak_w: null, gpu_s: 0, total_wh: 31 },
    });

    expect(view(nogpu).detail).toBe('CPU only');
    expect(view(nogpu).notes).toEqual(['activity.energy.noGpu']);
    expect(view(nogpu).legend).toBe('activity.energy.legend.cpu');
  });

  it('with no sensor at all there is nothing to show but the sentence, and a frame', () => {
    const none = history({
      sources: { cpu: null, gpu: null },
      currency: null,
      prices: [],
      totals: {
        cpu_wh: null,
        gpu_wh: null,
        total_wh: null,
        cpu_cost: null,
        gpu_cost: null,
        total_cost: null,
        cpu_mean_w: null,
        gpu_mean_w: null,
        total_mean_w: null,
        cpu_peak_w: null,
        gpu_peak_w: null,
        total_peak_w: null,
        recorded_s: 0,
        cpu_s: 0,
        gpu_s: 0,
        span_s: 3600,
      },
      buckets: [bucket(0, { cpu_wh: null, gpu_wh: null, total_wh: null, total_mean_w: null, cpu_mean_w: null, gpu_mean_w: null, recorded_s: 0, cpu_s: 0, gpu_s: 0 })],
    });
    const state = view(none, 'total', null);

    expect(state.hero).toBeNull();
    expect(state.empty).toBe(true);
    expect(state.notes).toEqual(['activity.energy.noSource', 'activity.energy.noPrice']);
    expect(state.summary).toBe('Power, CPU and GPU together, in the last 1 h: no measurement');
    expect(state.values).toEqual([null]);
  });

  it('marks a GPU whose energy is worked out from power readings', () => {
    expect(view(history({ sources: { cpu: 'hwmon', gpu: 'power' } })).gpuPower).toBe(true);
    expect(view(history({ sources: { cpu: 'hwmon', gpu: 'power' } }), 'cpu').gpuPower).toBe(false);
    expect(view(history()).gpuPower).toBe(false);
  });
});

describe('the amounts that are small, nothing or just begun', () => {
  it('a price of 0 is a price: the cost is 0.00', () => {
    const free = history({ totals: { ...history().totals, total_cost: 0 } });

    expect(view(free).hero).toEqual({ kind: 'cost', text: '€0.00' });
  });

  it('five minutes cost tenths of a cent: three decimals below a cent', () => {
    const short = history({ totals: { ...history().totals, total_cost: 0.0042, span_s: 300, recorded_s: 300, cpu_s: 300, gpu_s: 300 } });

    expect(view(short, 'total', TARIFF, en, 'm5').hero).toEqual({ kind: 'cost', text: '€0.004' });
  });

  it('an amount too small to show is "less than", never a zero', () => {
    const idle = history({ totals: { ...history().totals, total_cost: 0.0003, total_wh: 0.4 } });

    expect(view(idle).hero).toEqual({ kind: 'cost', text: `<${NBSP}€0.001` });
    expect(view(idle).kwh).toBe(`<${NBSP}0.001${NBSP}kWh`);
  });

  it('a ledger that has only just begun says what it has and how much of the range that is', () => {
    const fresh = history({ totals: { ...history().totals, recorded_s: 20, cpu_s: 20, gpu_s: 20, span_s: 300 } });

    expect(view(fresh, 'total', TARIFF, en, 'm5').detail).toContain(`Measured 20${NBSP}s of 5${NBSP}min`);
  });
});
