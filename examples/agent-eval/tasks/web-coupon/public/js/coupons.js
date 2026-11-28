import { subtotalCents } from "./totals.js";
import { checkMinimum } from "./rules.js";

export function applyCoupon(cart, coupon) {
  const subtotal = subtotalCents(cart);
  const min = checkMinimum(coupon, subtotal);
  if (!min.ok) return min;
  const off = coupon.kind === "percent" ? Math.round((subtotal * coupon.value) / 100) : coupon.value;
  return { ok: true, code: coupon.code, offCents: Math.min(off, subtotal) };
}
