import { toCents } from "../money.mjs";

// The EU shop exports net and VAT separately; the report counts gross.
export function euRows(records) {
  return records.map((r) => {
    const gross = Number(r.net_cents) + Number(r.vat_cents);
    return { region: "eu", id: r.id, cents: toCents(gross), currency: "EUR", refunded: r.state === "R" };
  });
}
