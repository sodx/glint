const RATES = { US: 0.07, CA: 0.13, DE: 0.19, NZ: 0.15 };

export function taxFor(cents, region) {
  return Math.round(cents * (RATES[region] ?? 0));
}
