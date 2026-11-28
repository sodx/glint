import { catalog, product } from "../services/catalog.mjs";
import { fromCents } from "../lib/money.mjs";

export function list(q) {
  const tag = q.get("tag");
  return { body: catalog().filter((p) => !tag || p.tags.includes(tag)).map((p) => ({ sku: p.sku, name: p.name, price: fromCents(p.cents) })) };
}

export function one(sku) {
  const p = product(sku);
  return p ? { body: { ...p, price: fromCents(p.cents) } } : { status: 404, body: { error: "no such product" } };
}
