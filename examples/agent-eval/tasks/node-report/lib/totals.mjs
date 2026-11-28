import { convert } from "./money.mjs";

const RATES = { USD: 1, GBP: 0.79, EUR: 0.92 };
const HOME = { us: "USD", uk: "GBP", eu: "EUR" };

/** Sum of each region's orders in its home currency, in cents. */
export function totalsByRegion(rows) {
  const out = {};
  for (const r of rows) out[r.region] = (out[r.region] || 0) + convert(r.cents, r.currency, HOME[r.region], RATES);
  return out;
}
