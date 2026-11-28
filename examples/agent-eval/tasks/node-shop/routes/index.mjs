import * as products from "./products.mjs";
import * as cart from "./cart.mjs";
import * as orders from "./orders.mjs";
import * as users from "./users.mjs";

const TABLE = [
  ["GET", /^\/health$/, () => ({ body: { ok: true } })],
  ["GET", /^\/products$/, (m, q) => products.list(q)],
  ["GET", /^\/products\/(\w+)$/, (m) => products.one(m[1])],
  ["GET", /^\/users\/(\w+)$/, (m) => users.one(m[1])],
  ["GET", /^\/cart\/(\w+)\/quote$/, (m) => cart.quote(m[1])],
  ["GET", /^\/orders\/(\w+)$/, (m) => orders.one(m[1])],
  ["GET", /^\/orders\/(\w+)\/invoice$/, (m) => orders.invoice(m[1])],
];

export async function route(method, path, query) {
  for (const [verb, re, handler] of TABLE) {
    const m = verb === method && path.match(re);
    if (m) return handler(m, query);
  }
  return { status: 404, body: { error: "not found" } };
}
