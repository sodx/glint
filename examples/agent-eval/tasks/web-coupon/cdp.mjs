// Drives headless Chrome through the DevTools protocol: open the cart, type a coupon, click Apply,
// read what the page shows. A fresh profile each time.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, existsSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export async function withCart(fn) {
  const chromePath = [process.env.CHROME, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome", "/usr/bin/chromium"].find((p) => p && existsSync(p));
  if (!chromePath) throw new Error("no Chrome found (set CHROME)");
  const port = 8400 + Math.floor(Math.random() * 300);
  const srv = spawn(process.execPath, ["server.mjs"], { env: { ...process.env, PORT: String(port) }, stdio: "ignore" });
  const profile = mkdtempSync(join(tmpdir(), "cart-cdp-"));
  const chrome = spawn(chromePath, ["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check", `--user-data-dir=${profile}`, "--remote-debugging-port=0", "about:blank"], { stdio: "ignore" });
  try {
    for (let i = 0; i < 50; i++) {
      try { await fetch(`http://127.0.0.1:${port}/api/cart`); break; } catch { await sleep(100); }
    }
    let devtools;
    for (let i = 0; i < 100 && !devtools; i++) {
      const f = join(profile, "DevToolsActivePort");
      if (existsSync(f)) devtools = readFileSync(f, "utf8").split("\n")[0].trim();
      else await sleep(100);
    }
    const target = await (await fetch(`http://127.0.0.1:${devtools}/json/new?http://127.0.0.1:${port}/`, { method: "PUT" })).json();
    const ws = new WebSocket(target.webSocketDebuggerUrl);
    await new Promise((r, j) => { ws.onopen = r; ws.onerror = j; });
    let id = 0;
    const pending = new Map();
    ws.onmessage = (m) => { const d = JSON.parse(m.data); if (pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); } };
    const send = (method, params = {}) => new Promise((r) => { pending.set(++id, r); ws.send(JSON.stringify({ id, method, params })); });
    const evaluate = async (expression) => (await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result?.result?.value;
    for (let i = 0; i < 50 && !(await evaluate("document.querySelector('#total')?.textContent")); i++) await sleep(100);
    const page = {
      async apply(code) {
        await evaluate(`document.querySelector('#coupon').value = ${JSON.stringify(code)}; document.querySelector('#apply').click(); true`);
        await sleep(700);
        return { total: await evaluate("document.querySelector('#total').textContent"), msg: await evaluate("document.querySelector('#msg').textContent") };
      },
      reload: async () => { await send("Page.reload"); await sleep(300); for (let i = 0; i < 50 && !(await evaluate("document.querySelector('#total')?.textContent")); i++) await sleep(100); },
    };
    const out = await fn(page);
    await sleep(800); // let the page's own requests land
    ws.close();
    return out;
  } finally {
    chrome.kill();
    srv.kill();
    await sleep(200);
    rmSync(profile, { recursive: true, force: true });
  }
}
