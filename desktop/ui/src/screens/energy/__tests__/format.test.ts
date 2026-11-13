import { describe, expect, it } from 'vitest';

import type { ElectricityRate } from '../../../api/energy';
import { createI18n } from '../../../i18n';
import { energyText, kwhText, money, noEnergyCounter, priceText, rateQualifiers, rateWords } from '../format';

const en = createI18n('en');
const de = createI18n('de');
const NBSP = ' ';

function rate(patch: Partial<ElectricityRate> = {}): ElectricityRate {
  return {
    basis: 'cpu_and_gpu',
    wh_per_million_output: 1312.5,
    cost_per_million_output: 0.42,
    currency: 'EUR',
    measured_pct: null,
    approximate: false,
    requests: 41,
    output_tokens: 182_340,
    few: false,
    ...patch,
  };
}

describe('kilowatt hours are written as a meter reads them', () => {
  it('has three digits under 1 kWh, two under 10 and one above', () => {
    expect(kwhText(0.1184, en)).toBe('0.118');
    expect(kwhText(1.2345, en)).toBe('1.23');
    expect(kwhText(38.84, en)).toBe('38.8');
    expect(kwhText(0.1184, de)).toBe('0,118');
  });

  it('takes watt hours and adds the unit with a no-break space', () => {
    expect(energyText(118.4, en)).toBe(`0.118${NBSP}kWh`);
    expect(energyText(9700, de)).toBe(`9,70${NBSP}kWh`);
  });
});

describe('money has the cents a small amount needs', () => {
  it('writes two decimals from a cent up, three below a cent, and 0.00 for nothing', () => {
    expect(money(12.4, 'EUR', en)).toBe('€12.40');
    expect(money(0.01, 'EUR', en)).toBe('€0.01');
    expect(money(0.0099, 'EUR', en)).toBe('€0.010');
    expect(money(0.004, 'EUR', en)).toBe('€0.004');
    expect(money(0, 'EUR', en)).toBe('€0.00');
  });

  it('never writes an amount that is not nothing as a zero: below a tenth of a cent it is "less than"', () => {
    expect(money(0.0004, 'EUR', en)).toBe(`<${NBSP}€0.001`);
    expect(money(0.0004, 'EUR', de)).toBe(`<${NBSP}0,001${NBSP}€`);
    expect(money(0.00049, 'EUR', en)).toBe(`<${NBSP}€0.001`);
    expect(money(0.0006, 'EUR', en)).toBe('€0.001');
    expect(energyText(0.4, en)).toBe(`<${NBSP}0.001${NBSP}kWh`);
    expect(energyText(0.4, de)).toBe(`<${NBSP}0,001${NBSP}kWh`);
    expect(energyText(0.6, en)).toBe(`0.001${NBSP}kWh`);
    expect(energyText(0, en)).toBe(`0.000${NBSP}kWh`);
  });

  it('keeps the decimals a currency has by its own custom: none for the yen, three for the dinar', () => {
    expect(money(1234, 'JPY', en)).toBe('¥1,234');
    expect(money(0.4, 'JPY', en)).toBe('¥0.4');
    expect(money(0.04, 'JPY', en)).toBe(`<${NBSP}¥0.1`);
    expect(money(12.5, 'KWD', en)).toBe('KWD\u00a012.500');
    expect(priceText(30, 'JPY', en)).toBe('¥30');
    expect(priceText(0.32, 'EUR', en)).toBe('€0.32');
  });

  it('chooses the digits of a kilowatt hour after rounding: 9.996 is 10.0, 0.9996 is 1.00', () => {
    expect(kwhText(9.996, en)).toBe('10.0');
    expect(kwhText(0.9996, en)).toBe('1.00');
    expect(kwhText(0.0004, en)).toBe('0.000');
    expect(kwhText(99.96, en)).toBe('100.0');
  });

  it('follows the language: the German comma and the currency after the number', () => {
    expect(money(12.4, 'EUR', de)).toBe(`12,40${NBSP}€`);
    expect(money(0.004, 'EUR', de)).toBe(`0,004${NBSP}€`);
    expect(money(0, 'EUR', de)).toBe(`0,00${NBSP}€`);
  });

  it('writes a code Intl refuses as it is, beside the number', () => {
    expect(money(2.5, 'euro', en)).toBe(`2.50${NBSP}euro`);
    expect(money(2.5, 'ZZZ', en)).toBe(`ZZZ${NBSP}2.50`);
  });

  it('keeps the cents of a price: two decimals, more when the price has them', () => {
    expect(priceText(0.32, 'EUR', en)).toBe('€0.32');
    expect(priceText(0.285, 'EUR', en)).toBe('€0.285');
    expect(priceText(0.32, 'EUR', de)).toBe(`0,32${NBSP}€`);
  });
});

describe('the qualifiers of a rate', () => {
  it('is empty for a rate of both parts that was measured in full', () => {
    expect(rateQualifiers(rate(), en)).toEqual([]);
    expect(rateWords(rate(), en)).toEqual([]);
  });

  it('says GPU only for the page, and how much was measured, approximate and few answers', () => {
    const odd = rate({ basis: 'gpu', measured_pct: 62, approximate: true, few: true });

    expect(rateWords(odd, en)).toEqual(['GPU only', '62% measured', 'approximate', 'few answers so far']);
    expect(rateQualifiers(odd, en)).toEqual(['62% measured', 'approximate', 'few answers so far']);
    expect(rateWords(odd, de)).toEqual(['nur GPU', expect.stringMatching(/^62\s?% gemessen$/) as unknown as string, 'ungefähr', 'erst wenige Antworten']);
  });
});

describe('a PC whose driver reports no energy counter (WIN-155)', () => {
  it('is a board that is read and states no cumulative energy, and nothing else', () => {
    expect(noEnergyCounter({ available: true, energy_mj: null })).toBe(true);
    expect(noEnergyCounter({ available: true })).toBe(true);
    expect(noEnergyCounter({ available: true, energy_mj: 12 })).toBe(false);
    expect(noEnergyCounter({ available: false, energy_mj: null })).toBe(false);
    expect(noEnergyCounter(null)).toBe(false);
  });

  it('is said in one sentence, which the model page reads from the Energy page', () => {
    expect(de.t('energy.rates.noCounter')).toContain('meldet keinen Energiezähler');
    expect(en.t('energy.rates.noCounter')).not.toBe(en.t('modelDetail.cost.none'));
  });
});
