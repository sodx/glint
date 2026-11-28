import { toCents } from "../money.mjs";

export function usRows(records) {
  return records.map((r) => ({ region: "us", id: r.order_id, cents: toCents(r.total_usd), currency: "USD", refunded: r.status === "refunded" }));
}
