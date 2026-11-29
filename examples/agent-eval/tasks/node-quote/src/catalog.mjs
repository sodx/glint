import { readFileSync } from "node:fs";

const CATALOG = JSON.parse(readFileSync(new URL("../data/catalog.json", import.meta.url)));

export function item(sku) {
  const it = CATALOG[sku];
  if (!it) {
    const err = new Error(`unknown sku ${sku}`);
    err.status = 400;
    throw err;
  }
  return it;
}
