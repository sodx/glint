import { cartOf } from "../services/carts.mjs";
import { quote as priceQuote } from "../services/pricing.mjs";
import { user, regionOf } from "../services/users.mjs";
import { fromCents } from "../lib/money.mjs";

export function quote(userId) {
  const u = user(userId);
  if (!u) return { status: 404, body: { error: "no such user" } };
  const q = priceQuote(cartOf(u.id), regionOf(u));
  return { body: { subtotal: fromCents(q.subtotal), tax: fromCents(q.tax), shipping: fromCents(q.shipping), total: fromCents(q.total) } };
}
