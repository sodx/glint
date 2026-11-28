import { fromCents } from "./money.mjs";

const SYMBOL = { us: "$", uk: "£", eu: "€" };

export function line(region, cents = 0) {
  return `${region.toUpperCase().padEnd(3)} ${SYMBOL[region]}${fromCents(cents).padStart(12)}`;
}
