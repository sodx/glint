// Exit 0 when the cart page shows all six lines and the right total. Loads the page in headless
// Chrome (a fresh profile each time) and reads the DOM after its scripts ran.
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const chrome = [process.env.CHROME, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome", "/usr/bin/chromium"].find((p) => p && existsSync(p));
if (!chrome) { console.log("no Chrome found (set CHROME)"); process.exit(2); }
const port = 8400 + Math.floor(Math.random() * 300);
const srv = spawn(process.execPath, ["server.mjs"], { env: { ...process.env, PORT: String(port) }, stdio: "ignore" });
const profile = mkdtempSync(join(tmpdir(), "cart-check-"));
let code = 1;
try {
  for (let i = 0; i < 50; i++) {
    try { await fetch(`http://127.0.0.1:${port}/`); break; } catch { await new Promise((r) => setTimeout(r, 100)); }
  }
  const dom = execFileSync(chrome, ["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check", `--user-data-dir=${profile}`,
    "--virtual-time-budget=4000", "--dump-dom", `http://127.0.0.1:${port}/?user=u7`], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"], timeout: 30000 });
  // give the page's own requests (if any) a moment to land before the server stops
  await new Promise((r) => setTimeout(r, 500));
  const rows = [...dom.matchAll(/<tr><td>(.*?)<\/td><td>(.*?)<\/td><td class="amount">(.*?)<\/td><\/tr>/g)].map((m) => m.slice(1).join(" | "));
  const total = (dom.match(/<p id="total">(.*?)<\/p>/) || [])[1];
  const want = ["Keyboard |  | €49.00", "Desk pad | × 2 | €30.00", "Starter kit |  | €60.00", "Gift card |  | €25.00", "USB-C cable | × 3 | €27.00", "Mouse |  | €19.00"];
  if (dom.includes("Loading your cart")) console.log("the page still says \"Loading your cart…\"");
  else if (JSON.stringify(rows) !== JSON.stringify(want)) console.log(`wrong lines: ${JSON.stringify(rows)}`);
  else if (total !== "Total €210.00") console.log(`wrong total: ${total}`);
  else { console.log("cart page ok"); code = 0; }
} finally {
  srv.kill();
  rmSync(profile, { recursive: true, force: true });
}
process.exit(code);
