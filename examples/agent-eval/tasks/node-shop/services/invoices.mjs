import { quote } from "./pricing.mjs";
import { user } from "./users.mjs";
import { shippingFor } from "./shipping.mjs";
import { addBusinessDays, isoDate } from "../lib/dates.mjs";

const PAYMENT_TERMS_DAYS = 14;

export function invoiceFor(order) {
  const u = user(order.user);
  const region = u.region;
  const q = quote(order.lines, region);
  const placed = new Date(order.placed + "T12:00:00Z");
  const ship = shippingFor(order.lines, region);
  return {
    ...q,
    due: isoDate(addBusinessDays(placed, PAYMENT_TERMS_DAYS)),
    shipsBy: isoDate(addBusinessDays(placed, ship.days)),
  };
}
