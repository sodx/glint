// Monthly sales report: loads every region's export, sums the orders, prints one line per region.
import { loadRegion } from "./lib/load.mjs";
import { totalsByRegion } from "./lib/totals.mjs";
import { line } from "./lib/format.mjs";

const month = process.argv[2] || "2026-03";
const regions = ["us", "uk", "eu"];
const rows = regions.flatMap((r) => loadRegion(r, month));
const totals = totalsByRegion(rows);
for (const r of regions) console.log(line(r, totals[r]));
