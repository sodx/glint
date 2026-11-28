import { formatMoney } from "./money.js";

export function checkMinimum(coupon, subtotal) {
  if (subtotal < coupon.min.cents) {
    return { ok: false, reason: `This coupon needs an order of at least ${formatMoney(coupon.min.cents)}.` };
  }
  return { ok: true };
}
