import { item } from "./catalog.mjs";
import { cents } from "./money.mjs";

export function priceLines(items) {
  return items.map(({ sku, qty }) => {
    if (!Number.isInteger(qty) || qty < 1) {
      const err = new Error(`bad quantity for ${sku}`);
      err.status = 400;
      throw err;
    }
    const it = item(sku);
    return { sku, qty, unit: it.price, vat: it.vat, total: cents(it.price * qty), discount: 0 };
  });
}
