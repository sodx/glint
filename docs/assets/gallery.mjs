// Snapshots of the design gallery (/gallery): every component in every state, light and dark, at
// the window's narrow width and a wide one. Headless Chrome over the DevTools protocol, nothing to
// install (Node 22+).
//
//   node docs/assets/gallery.mjs http://127.0.0.1:23730                 writes docs/assets/gallery/*.png
//   node docs/assets/gallery.mjs http://127.0.0.1:23730 --check         compares with those, writes nothing
//   node docs/assets/gallery.mjs http://127.0.0.1:23730 --out <dir> [--against <dir>]
//
// --check (or --against <dir>) is the visual regression test: each new picture is compared pixel by
// pixel with the stored one, a picture of the differences goes to <out>/diff-*.png, and the exit
// code is 1 when any snapshot moved more than --tolerance percent of its pixels (default 0.05).
// After an intended change, run it once without --check and commit the new pictures.
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync, readFileSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const base = args.find((a) => /^https?:/.test(a));
const opt = (name, d) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : d; };
if (!base) { console.error("usage: node docs/assets/gallery.mjs <glintd url> [--check] [--out dir] [--against dir] [--tolerance pct]"); process.exit(2); }
const stored = join(dirname(fileURLToPath(import.meta.url)), "gallery");
const check = args.includes("--check");
const work = mkdtempSync(join(tmpdir(), "glint-gallery-"));
const out = opt("--out", check ? join(work, "now") : stored);
const against = opt("--against", check ? stored : null);
const tolerance = Number(opt("--tolerance", "0.05"));
mkdirSync(out, { recursive: true });

const chromePath = process.env.CHROME || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const port = 9300 + Math.floor(Math.random() * 600);
const chrome = spawn(chromePath, ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${join(work, "profile")}`,
  "--hide-scrollbars", "--no-first-run", "--lang=en-US", "--font-render-hinting=none", "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function target() {
  for (let i = 0; i < 60; i++) {
    try {
      const page = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page");
      if (page) return page.webSocketDebuggerUrl;
    } catch {}
    await sleep(200);
  }
  throw new Error("Chrome did not start");
}
const ws = new WebSocket(await target());
await new Promise((r) => ws.addEventListener("open", r, { once: true }));
let seq = 0;
const waiting = new Map();
ws.addEventListener("message", (m) => {
  const msg = JSON.parse(m.data);
  if (msg.id && waiting.has(msg.id)) { waiting.get(msg.id)(msg); waiting.delete(msg.id); }
});
const cdp = (method, params = {}) => new Promise((resolve, reject) => {
  const id = ++seq;
  waiting.set(id, (msg) => (msg.error ? reject(new Error(`${method}: ${msg.error.message}`)) : resolve(msg.result)));
  ws.send(JSON.stringify({ id, method, params }));
});
const js = async (expression) => {
  const r = await cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description || expression);
  return r.result.value;
};

// Still pictures: no animation, no caret, a fixed time zone; the gallery's own times are fixed.
await cdp("Emulation.setTimezoneOverride", { timezoneId: "UTC" });
const still = `const s = document.createElement("style"); s.textContent = "*, *::before, *::after { animation: none !important; transition: none !important; caret-color: transparent !important; }"; document.head.appendChild(s);`;

const shots = [];
for (const width of [560, 1280]) for (const theme of ["light", "dark"]) {
  const name = `gallery-${width}-${theme}.png`;
  await cdp("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: false });
  await cdp("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: theme }] });
  await cdp("Page.navigate", { url: `${base.replace(/\/$/, "")}/gallery?theme=${theme}` });
  await sleep(1500);
  await js(`document.fonts.ready.then(() => { ${still} })`);
  const height = await js("Math.ceil(document.documentElement.scrollHeight)");
  await cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
  await sleep(300);
  const shot = await cdp("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, name), Buffer.from(shot.data, "base64"));
  shots.push(name);
}

let failed = 0;
if (against) {
  // Compared inside Chrome: both pictures on a canvas, pixel by pixel.
  await cdp("Emulation.setDeviceMetricsOverride", { width: 800, height: 600, deviceScaleFactor: 1, mobile: false });
  await cdp("Page.navigate", { url: "about:blank" });
  await sleep(200);
  for (const name of shots) {
    const old = join(against, name);
    if (!existsSync(old)) { console.log(`${name}: no stored picture in ${against}`); failed++; continue; }
    const a = readFileSync(old).toString("base64"), b = readFileSync(join(out, name)).toString("base64");
    const r = await js(`(async () => {
      const load = (d) => new Promise((ok, no) => { const i = new Image(); i.onload = () => ok(i); i.onerror = no; i.src = "data:image/png;base64," + d; });
      const [a, b] = await Promise.all([load(${JSON.stringify(a)}), load(${JSON.stringify(b)})]);
      if (a.width !== b.width || a.height !== b.height) return { size: [a.width, a.height, b.width, b.height] };
      const c = document.createElement("canvas"); c.width = a.width; c.height = a.height; const x = c.getContext("2d", { willReadFrequently: true });
      x.drawImage(a, 0, 0); const pa = x.getImageData(0, 0, c.width, c.height);
      x.drawImage(b, 0, 0); const pb = x.getImageData(0, 0, c.width, c.height);
      const d = x.createImageData(c.width, c.height); let n = 0;
      for (let i = 0; i < pa.data.length; i += 4) {
        const diff = Math.abs(pa.data[i] - pb.data[i]) + Math.abs(pa.data[i + 1] - pb.data[i + 1]) + Math.abs(pa.data[i + 2] - pb.data[i + 2]);
        const g = (pb.data[i] + pb.data[i + 1] + pb.data[i + 2]) / 12;
        if (diff > 24) { n++; d.data.set([255, 0, 80, 255], i); } else d.data.set([g, g, g, 255], i);
      }
      x.putImageData(d, 0, 0);
      return { n, total: c.width * c.height, png: n ? c.toDataURL("image/png").split(",")[1] : null };
    })()`);
    if (r.size) { console.log(`${name}: size changed from ${r.size[0]}x${r.size[1]} to ${r.size[2]}x${r.size[3]}`); failed++; continue; }
    const pct = (r.n / r.total) * 100;
    if (r.png) writeFileSync(join(out, `diff-${name}`), Buffer.from(r.png, "base64"));
    const bad = pct > tolerance;
    if (bad) failed++;
    console.log(`${name}: ${r.n} pixels differ (${pct.toFixed(3)}%)${bad ? `, over ${tolerance}%; see ${join(out, "diff-" + name)}` : ""}`);
  }
} else console.log(`wrote ${shots.map((s) => join(out, s)).join(", ")}`);

ws.close();
// Chrome keeps writing its profile for a moment after the kill: remove it once Chrome has exited,
// and never fail the run over a temp folder.
const exited = new Promise((r) => chrome.once("exit", r));
chrome.kill();
await Promise.race([exited, sleep(3000)]);
try { rmSync(!failed && check ? work : join(work, "profile"), { recursive: true, force: true, maxRetries: 5, retryDelay: 100 }); } catch {}
process.exit(failed ? 1 : 0);
