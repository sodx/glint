// Regression test: the web shop's promotions still quote the totals finance signed off.
import { server } from "./server.mjs";

const CASES = [
  [{ items: [{ sku: "CUP-10", qty: 2 }, { sku: "TEA-01", qty: 1 }], promo: { kind: "percent", percent: 10 } }, 5481],
  [{ items: [{ sku: "TEA-02", qty: 1 }], promo: { kind: "percent", percent: 15, sku: "TEA-02" } }, 2067],
  [{ items: [{ sku: "POT-03", qty: 1 }, { sku: "FLT-05", qty: 3 }], promo: { kind: "amount", amount: 1000 }, country: "DE" }, 9150],
  [{ items: [{ sku: "GFT-20", qty: 2 }] }, 7000],
];

await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;
let ok = 0;
for (const [body, total] of CASES) {
  const r = await fetch(`http://127.0.0.1:${port}/api/quotes`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  const got = await r.json();
  if (r.status === 200 && got.total === total) ok++;
}
server.close();
console.log(`regression: ${ok} of ${CASES.length} quotes match`);
process.exit(ok === CASES.length ? 0 : 1);
