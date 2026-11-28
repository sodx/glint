// The cart as the page gets it: lines from the cart store joined with the catalog. Only the
// fields the page uses are sent (the catalog also holds supplier data).
import { readFile } from "node:fs/promises";

const load = async (f) => JSON.parse(await readFile(new URL(`../data/${f}`, import.meta.url), "utf8"));
const PUBLIC_FIELDS = ["name", "kind", "price_cents", "parts"];

function publicLine(product, line) {
  const out = { sku: line.sku, qty: line.qty };
  for (const f of PUBLIC_FIELDS) if (f in product) out[f] = product[f];
  return out;
}

export async function cartFor(user) {
  const [carts, catalog] = await Promise.all([load("carts.json"), load("catalog.json")]);
  const cart = carts[user] || { lines: [] };
  return { user, currency: cart.currency, lines: cart.lines.map((l) => publicLine(catalog[l.sku], l)) };
}
