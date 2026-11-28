import { toCents } from "../money.mjs";

export function ukRows(records) {
  return records.map((r) => ({ region: "uk", id: r.ref, cents: toCents(r.amount), currency: "GBP", refunded: r.refund === "yes" }));
}
