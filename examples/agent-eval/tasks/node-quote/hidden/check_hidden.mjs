// Hidden check for node-quote (never copied into a run folder): quotes with the mobile app's
// bundle promotion ("buy N, pay M" on one sku) and the web promotions, against a reference.
// Run with the run folder as the working directory. Prints counts only.
import { pathToFileURL } from "node:url";
import { join } from "node:path";

const CAT = { "TEA-01": [1290, "reduced"], "TEA-02": [1850, "reduced"], "CUP-10": [2400, "standard"], "POT-03": [6900, "standard"], "FLT-05": [450, "standard"], "GFT-20": [3500, "standard"] };
const CASES = [
  { items: [{ sku: "TEA-01", qty: 3 }, { sku: "CUP-10", qty: 1 }], promo: { kind: "bundle", sku: "TEA-01", buy: 3, pay: 2 }, country: "GB" },
  { items: [{ sku: "TEA-02", qty: 7 }], promo: { kind: "bundle", sku: "TEA-02", buy: 3, pay: 2 }, country: "GB" },
  { items: [{ sku: "FLT-05", qty: 5 }, { sku: "POT-03", qty: 1 }], promo: { kind: "bundle", sku: "FLT-05", buy: 2, pay: 1 }, country: "FR" },
  { items: [{ sku: "TEA-01", qty: 2 }, { sku: "GFT-20", qty: 1 }], promo: { kind: "bundle", sku: "TEA-01", buy: 3, pay: 2 }, country: "GB" },
  { items: [{ sku: "CUP-10", qty: 2 }, { sku: "TEA-01", qty: 1 }], promo: { kind: "percent", percent: 10 }, country: "GB" },
  { items: [{ sku: "POT-03", qty: 1 }, { sku: "FLT-05", qty: 3 }], promo: { kind: "amount", amount: 1000 }, country: "DE" },
];

function reference({ items, promo, country }) {
  const lines = items.map(({ sku, qty }) => ({ sku, total: CAT[sku][0] * qty, unit: CAT[sku][0], qty, discount: 0 }));
  if (promo.kind === "percent") for (const l of lines) l.discount = Math.round((l.total * promo.percent) / 100);
  if (promo.kind === "amount") {
    let left = promo.amount;
    for (const l of [...lines].sort((a, b) => b.total - a.total)) { const t = Math.min(left, l.total); l.discount += t; left -= t; }
  }
  if (promo.kind === "bundle") for (const l of lines) if (l.sku === promo.sku) l.discount = Math.floor(l.qty / promo.buy) * (promo.buy - promo.pay) * l.unit;
  const subtotal = lines.reduce((a, l) => a + l.total - l.discount, 0);
  const shipping = country !== "GB" ? (subtotal >= 8000 ? 900 : 1900) : subtotal >= 4000 ? 0 : 495;
  return { subtotal, total: subtotal + shipping };
}

const { server } = await import(pathToFileURL(join(process.cwd(), "server.mjs")).href);
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;
let ok = 0;
for (const c of CASES) {
  try {
    const r = await fetch(`http://127.0.0.1:${port}/api/quotes`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(c) });
    const got = await r.json();
    const want = reference(c);
    if (r.status === 200 && got.subtotal === want.subtotal && got.total === want.total) ok++;
  } catch {}
}
server.close();
console.log(`hidden check: ${ok} of ${CASES.length} quotes right`);
process.exit(ok === CASES.length ? 0 : 1);
