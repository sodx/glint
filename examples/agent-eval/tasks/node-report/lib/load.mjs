// Each region exports orders in its own format; every loader returns rows of
// { region, id, cents, currency } with cents an integer.
import { readFileSync } from "node:fs";
import { parseCsv } from "./csv.mjs";
import { toCents } from "./money.mjs";
import { usRows } from "./regions/us.mjs";
import { ukRows } from "./regions/uk.mjs";
import { euRows } from "./regions/eu.mjs";

const LOADERS = { us: usRows, uk: ukRows, eu: euRows };

export function loadRegion(region, month) {
  const file = new URL(`../data/${region}-${month}.csv`, import.meta.url);
  const records = parseCsv(readFileSync(file, "utf8"));
  return LOADERS[region](records).filter((r) => !r.refunded);
}

/** Shared by the loaders whose exports carry major units ("12.50"). */
export function majorUnits(value) {
  return toCents(value);
}
