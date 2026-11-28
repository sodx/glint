// Flat rate per region plus a per-item charge; days are business days to dispatch.
const ZONES = {
  US: { base: 500, perItem: 100, days: 2 },
  CA: { base: 900, perItem: 150, days: 4 },
  DE: { base: 1200, perItem: 200, days: 5 },
  NZ: { base: 1800, perItem: 250, days: 7 },
};

export function shippingFor(items, region) {
  const zone = ZONES[region];
  const count = items.reduce((n, i) => n + i.qty, 0);
  return { cents: zone.base + zone.perItem * count, days: zone.days };
}
