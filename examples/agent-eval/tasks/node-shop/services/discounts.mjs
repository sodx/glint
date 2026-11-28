// 10 % off a line from the fifth unit on; "bundle" products 5 % off whatever the quantity.
import { product } from "./catalog.mjs";

export function applyDiscounts(items) {
  return items.map((i) => {
    const p = product(i.sku);
    let rate = i.qty >= 5 ? 0.1 : 0;
    if (p.tags.includes("bundle")) rate = Math.max(rate, 0.05);
    return { ...i, cents: Math.round(i.cents * (1 - rate)) };
  });
}
