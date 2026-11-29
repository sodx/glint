// Promotions the apps send with a quote. Each one lowers line discounts; totals are computed after.
import { cents, pct, sum } from "./money.mjs";

function percentOff(lines, promo) {
  for (const l of lines) if (!promo.sku || l.sku === promo.sku) l.discount += pct(l.total, promo.percent);
}

function amountOff(lines, promo) {
  // Spread a fixed amount over the lines, largest first, never below zero.
  let left = promo.amount;
  for (const l of [...lines].sort((a, b) => b.total - a.total)) {
    const take = Math.min(left, l.total - l.discount);
    l.discount += take;
    left -= take;
  }
}

const KINDS = { percent: percentOff, amount: amountOff };

export function applyPromo(lines, promo) {
  if (!promo) return lines;
  const apply = KINDS[promo.kind] || amountOff;
  apply(lines, promo);
  for (const l of lines) cents(l.discount);
  cents(sum(lines.map((l) => l.discount)));
  return lines;
}
