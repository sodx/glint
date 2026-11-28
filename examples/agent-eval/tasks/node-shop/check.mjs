// Exit 0 when all six endpoints answer right. The server's own output goes to its log, not here.
import { spawn } from "node:child_process";

const port = 8700 + Math.floor(Math.random() * 300);
const srv = spawn(process.execPath, ["server.mjs"], { env: { ...process.env, PORT: String(port) }, stdio: "ignore" });
const want = {
  "/health": { ok: true },
  "/products?tag=desk": [
    { sku: "kb1", name: "Keyboard", price: "49.00" }, { sku: "ms2", name: "Mouse", price: "19.00" }, { sku: "dk3", name: "Desk kit", price: "89.00" }],
  "/users/u3": { id: "u3", name: "Cleo", region: "NZ" },
  "/cart/u3/quote": { subtotal: "84.55", tax: "12.68", shipping: "20.50", total: "117.73" },
  "/orders/o1/invoice": { id: "o1", due: "2026-03-20", ships_by: "2026-03-04", subtotal: "87.00", tax: "6.09", shipping: "8.00", total: "101.09" },
  "/orders/o2/invoice": { id: "o2", due: "2026-03-25", ships_by: "2026-03-16", subtotal: "94.55", tax: "14.18", shipping: "25.50", total: "134.23" },
};
let failed = 0;
try {
  for (let i = 0; i < 50; i++) {
    try { await fetch(`http://127.0.0.1:${port}/health`); break; } catch { await new Promise((r) => setTimeout(r, 100)); }
  }
  for (const [path, body] of Object.entries(want)) {
    const r = await fetch(`http://127.0.0.1:${port}${path}`);
    const got = await r.json().catch(() => null);
    if (r.status !== 200) { console.log(`GET ${path}: HTTP ${r.status}`); failed++; }
    else if (JSON.stringify(got) !== JSON.stringify(body)) { console.log(`GET ${path}: wrong answer ${JSON.stringify(got)}`); failed++; }
    else console.log(`GET ${path}: ok`);
  }
} finally {
  srv.kill();
}
process.exit(failed ? 1 : 0);
