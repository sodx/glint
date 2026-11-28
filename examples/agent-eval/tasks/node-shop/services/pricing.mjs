import { product } from "./catalog.mjs";
import { taxFor } from "./tax.mjs";
import { shippingFor } from "./shipping.mjs";
import { applyDiscounts } from "./discounts.mjs";

/** Subtotal, tax, shipping and total (cents) for lines [{ sku, qty }] shipped to region. */
export function quote(lines, region) {
  const items = lines.map((l) => ({ ...l, cents: product(l.sku).cents }));
  const subtotal = applyDiscounts(items).reduce((s, i) => s + i.cents * i.qty, 0);
  const tax = taxFor(subtotal, region);
  const shipping = shippingFor(items, region).cents;
  return { subtotal, tax, shipping, total: subtotal + tax + shipping };
}
