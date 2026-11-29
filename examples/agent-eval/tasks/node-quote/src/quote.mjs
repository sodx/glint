import { priceLines } from "./lines.mjs";
import { applyPromo } from "./promos.mjs";
import { vatOf } from "./tax.mjs";
import { shippingFor } from "./shipping.mjs";
import { cents, sum } from "./money.mjs";

export function quote({ items, promo, country = "GB" }) {
  const lines = applyPromo(priceLines(items), promo);
  const subtotal = cents(sum(lines.map((l) => l.total - l.discount)));
  const shipping = shippingFor(subtotal, country);
  return { lines, subtotal, shipping, total: subtotal + shipping, vat: vatOf(lines) };
}
