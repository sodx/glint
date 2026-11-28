import { readFile } from "node:fs/promises";

const load = async (f) => JSON.parse(await readFile(new URL(`../data/${f}`, import.meta.url), "utf8"));

export async function cart() {
  return load("cart.json");
}

/** A coupon as the page needs it: what it takes off, and the order minimum when it has one. */
export async function coupon(code) {
  const all = await load("coupons.json");
  const c = all[code.trim().toUpperCase()];
  if (!c || c.expired) return null;
  const out = { code: code.trim().toUpperCase(), kind: c.kind, value: c.value };
  if (c.min_order_cents) out.min = { cents: c.min_order_cents };
  return out;
}
