import { order } from "../services/orders.mjs";
import { invoiceFor } from "../services/invoices.mjs";
import { fromCents } from "../lib/money.mjs";

export function one(id) {
  const o = order(id);
  return o ? { body: { id: o.id, user: o.user, placed: o.placed, lines: o.lines.length } } : { status: 404, body: { error: "no such order" } };
}

export function invoice(id) {
  const o = order(id);
  if (!o) return { status: 404, body: { error: "no such order" } };
  const inv = invoiceFor(o);
  return { body: { id: o.id, due: inv.due, ships_by: inv.shipsBy, subtotal: fromCents(inv.subtotal), tax: fromCents(inv.tax), shipping: fromCents(inv.shipping), total: fromCents(inv.total) } };
}
