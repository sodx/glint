// Runs Glint's React Native module (src/react-native-core.js) in Node with what React Native gives
// it faked: __DEV__, ErrorUtils (as React Native's error-guard polyfill), Platform, Metro's dev
// server with /symbolicate, and XMLHttpRequest. Checks what reaches glintd.
//
//   node sdks/js/test/react-native.mjs                 # a fake glintd in this process; exit 1 on failure
//   node sdks/js/test/react-native.mjs --glint URL     # send to a real (sandbox) glintd instead
//
// The second form is what examples/frameworks/check.py uses; it prints the run id and the checks
// on the device side, and check.py reads the events back from glintd.
import http from "node:http";

const args = process.argv.slice(2);
const realGlint = args[0] === "--glint" ? args[1] : null;
const project = args[2] === "--project" ? args[3] : undefined;
const results = [];
const check = (ok, what) => results.push([!!ok, what]);

// ---- one server plays Metro (symbolicate) and, without --glint, glintd
const received = [];
const symbolicated = [];
const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    if (req.url === "/v1/events") {
      received.push(...JSON.parse(body));
      res.writeHead(202).end("{}");
    } else if (req.url === "/symbolicate") {
      const { stack } = JSON.parse(body);
      symbolicated.push(stack.length);
      // Bundle positions to source files, as Metro does with its source maps.
      const out = stack.map((f) => ({
        ...f,
        file: /react-native-core/.test(f.file) ? "/proj/node_modules/glint-sdk/src/react-native-core.js" : "/proj/App.js",
        collapse: /react-native-core/.test(f.file) || undefined,
      }));
      res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ stack: out, codeFrame: null }));
    } else if (req.url === "/api/orders") {
      res.writeHead(500).end("no");
    } else {
      res.writeHead(404).end();
    }
  });
});
// Two ports, as glintd and Metro are two servers: the app tells their requests apart by address.
const metroServer = http.createServer((req, res) => server.emit("request", req, res));
await new Promise((r) => server.listen(0, "127.0.0.1", r));
await new Promise((r) => metroServer.listen(0, "127.0.0.1", r));
const port = server.address().port;
const metro = `http://127.0.0.1:${metroServer.address().port}/`;

// ---- React Native's globals
const original = [];
let handler = (e, fatal) => original.push([e, fatal]);
globalThis.ErrorUtils = {
  setGlobalHandler: (h) => (handler = h),
  getGlobalHandler: () => handler,
  reportError: (e) => handler(e, false),
  reportFatalError: (e) => handler(e, true),
};
class FakeXHR {
  constructor() {
    this.listeners = {};
    this.status = 0;
  }
  addEventListener(type, fn) {
    (this.listeners[type] ||= []).push(fn);
  }
  open(method, url) {
    this.method = method;
    this.url = url;
  }
  send() {
    // Answers like a server: /api/orders 500, unreachable.invalid a network error, else 200.
    setTimeout(() => {
      if (this.url.includes("unreachable.invalid")) (this.listeners.error || []).forEach((f) => f());
      else this.status = this.url.endsWith("/api/orders") ? 500 : 200;
      (this.listeners.loadend || []).forEach((f) => f());
    }, 5);
  }
}
globalThis.XMLHttpRequest = FakeXHR;
const consoleSeen = [];
for (const level of ["error", "warn"]) console[level] = (...a) => consoleSeen.push([level, a]);

const core = await import(new URL("../src/react-native-core.js", import.meta.url).href);
const Platform = { OS: "ios", Version: "18.2", isPad: false, constants: { osVersion: "18.2", interfaceIdiom: "phone", systemName: "iOS" } };
const getDevServer = () => ({ url: metro, bundleLoadedFromServer: true });

// ---- release builds: nothing
globalThis.__DEV__ = false;
check(core.install({}, { Platform, getDevServer }) === undefined && globalThis.glint === undefined && globalThis.__glint === undefined, "with __DEV__ false it installs nothing");

// ---- where events go, per device
const url = (host, o = {}) => core.glintUrl(o, host);
check(url("localhost") === "http://127.0.0.1:23600", "iOS simulator (Metro on localhost): 127.0.0.1:23600");
check(url("10.0.2.2") === "http://10.0.2.2:23600", "Android emulator: 10.0.2.2:23600");
check(url("192.168.1.20") === "http://192.168.1.20:23601" && url("192.168.1.20", { lanPort: 23700 }) === "http://192.168.1.20:23700", "phone on Wi-Fi: the Mac's LAN address on the remote_addr port");
check(url("10.0.2.2", { url: "http://10.0.0.5:9000/" }) === "http://10.0.0.5:9000", "an explicit url wins");
const emu = core.deviceInfo({ OS: "android", Version: 35, constants: { Release: "15", Model: "sdk_gphone64_arm64", Fingerprint: "google/sdk_gphone64_arm64/emu64a:15" } }, "10.0.2.2");
const pixel = core.deviceInfo({ OS: "android", Version: 34, constants: { Release: "14", Model: "Pixel 8", Fingerprint: "google/shiba/shiba:14/user" } }, "localhost");
check(emu.label === "Android 15 emulator (sdk_gphone64_arm64)" && pixel.label === "Android 14 device (Pixel 8)", `Android labels: ${emu.label}; ${pixel.label}`);
check(core.deviceInfo(Platform, "192.168.1.20").label === "iOS 18.2 device (iPhone)", "an iPhone on Wi-Fi is a device");

// ---- development
globalThis.__DEV__ = true;
const options = realGlint ? { url: realGlint, cwd: "/proj", project } : { port, cwd: "/proj", project };
const glint = core.install(options, { Platform, getDevServer });
check(typeof glint === "function" && globalThis.glint === glint, "installs the global glint()");
check(core.install(options, { Platform, getDevServer }) === glint, "a second install is the same one");

function placeOrder(order) {
  glint({ order, total: 42.5 }).label("order");
}
placeOrder(17);

// An uncaught error: ours first, then the handler React Native had (the red box).
const fatal = new TypeError("Cannot read property 'sku' of undefined");
globalThis.ErrorUtils.reportFatalError(fatal);
check(original.length === 1 && original[0][0] === fatal && original[0][1] === true, "the previous ErrorUtils handler still gets the error");

// A library sets its own handler, chaining to ours: reported once, both still called.
let libCalls = 0;
const prev = globalThis.ErrorUtils.getGlobalHandler();
globalThis.ErrorUtils.setGlobalHandler((e, f) => {
  libCalls++;
  prev(e, f);
});
const second = new Error("second handler");
globalThis.ErrorUtils.reportError(second);
check(libCalls === 1 && original.length === 2, "a handler set later is chained too");

console.error("Warning: %s failed", "Checkout");
// React Native 0.7x and later: unhandled rejections reach console.error as an Error with the reason as cause.
console.error(Object.assign(new Error('Uncaught (in promise, id: 0): "RangeError: quantity must be positive"'), { cause: new RangeError("quantity must be positive") }));
// Older React Native: a warning with the reason and its stack as text.
console.warn("Possible Unhandled Promise Rejection (id: 1):\nError: legacy rejection\n    at fetchCart (http://127.0.0.1:8081/index.bundle?platform=ios:10:20)");
check(consoleSeen.length === 3, "console output still reaches the console");

for (const target of [`${metro}api/orders`, "http://unreachable.invalid/cart", `${metro}api/ok`, `${metro}symbolicate`]) {
  const x = new XMLHttpRequest();
  x.open(target.endsWith("symbolicate") ? "POST" : "GET", target);
  x.send();
}
await new Promise((r) => setTimeout(r, 900));
glint.flush();
await new Promise((r) => setTimeout(r, 400));

if (realGlint) {
  console.log(JSON.stringify({ run: globalThis.__glint.run, results }));
  server.close();
  metroServer.close();
  process.exit(results.every(([ok]) => ok) ? 0 : 1);
}

// ---- what glintd got
const by = (fn) => received.filter(fn);
const started = by((e) => e.payload?.message?.startsWith("app started"));
check(started.length === 1 && started[0].origin.host === "iOS 18.2 simulator (iPhone)" && started[0].origin.runtime === "react-native" && started[0].origin.cwd === "/proj", `the run starts with the device: ${started[0]?.origin?.host}`);
const value = by((e) => e.kind === "core.value")[0];
check(value?.payload?.value?.order === 17 && value.origin.file === "/proj/App.js" && value.origin.line > 0, "glint() sends the value with its place in the source (symbolicated)");
check(by((e) => e.kind === "core.update" && e.payload?.meta?.label === "order").length === 1, ".label() works on what glint() returns");
const ex = (msg) => by((e) => e.kind === "core.exception" && String(e.payload.message).includes(msg));
const f = ex("Cannot read property")[0];
check(f?.payload?.class === "TypeError" && f.meta?.label === "fatal" && f.meta?.level === "fatal" && f.payload.frames?.[0]?.file === "/proj/App.js", "an uncaught fatal error arrives with symbolicated frames");
check(ex("second handler").length === 1 && ex("Cannot read property").length === 1, "each error arrives once");
check(by((e) => e.kind === "core.log" && e.meta?.level === "error" && e.payload.message === "Warning: Checkout failed").length === 1, "console.error arrives formatted");
const rej = ex("quantity must be positive")[0];
check(rej?.payload?.class === "RangeError" && rej.meta?.label === "unhandled rejection", "an unhandled rejection arrives with the reason's class");
check(ex("legacy rejection")[0]?.meta?.label === "unhandled rejection", "the older unhandled rejection warning arrives as an exception");
const reqs = by((e) => e.meta?.label === "request");
check(reqs.some((e) => e.payload.message === `GET ${metro}api/orders → 500` && e.meta.level === "error"), "a 500 response arrives as an error");
check(reqs.some((e) => e.payload.message.includes("unreachable.invalid") && e.payload.message.includes("network error")), "a request that never got an answer arrives");
check(reqs.length === 2, "successful requests, Metro's own and Glint's own are not reported");
check(received.every((e) => e.run === received[0].run && e.origin.sdk?.startsWith("glint-react-native/")), "one run, one SDK name");
check(symbolicated.length > 0, "stacks were symbolicated by Metro");

// ---- a phone on Wi-Fi: Metro at this machine's LAN address, glintd's phones listener behind a token
const lanIps = Object.values((await import("node:os")).networkInterfaces()).flat().filter((i) => i && i.family === "IPv4" && !i.internal).map((i) => i.address);
const probe = http.createServer((_, res) => res.end("ok"));
await new Promise((r) => probe.listen(0, "0.0.0.0", r));
let lanIp = null;
for (const ip of lanIps) {
  // Some interfaces (VPNs, bridges) do not answer this machine's own connections.
  const ok = await fetch(`http://${ip}:${probe.address().port}/`, { signal: AbortSignal.timeout(500) }).then(() => true, () => false);
  if (ok) {
    lanIp = ip;
    break;
  }
}
probe.close();
probe.closeAllConnections?.();
if (lanIp) {
  const phoneEvents = [];
  let listenerOn = false;
  const token = "t0ken-of-this-session";
  const phonesListener = http.createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      if (req.headers["x-glint"] !== "1" || req.headers["x-glint-token"] !== token) return res.writeHead(401).end();
      phoneEvents.push(...JSON.parse(body));
      res.writeHead(202).end("{}");
    });
  });
  await new Promise((r) => phonesListener.listen(0, "0.0.0.0", r));
  const lanMetro = http.createServer((req, res) => {
    if (req.url === "/glint/devices") return res.writeHead(200).end(JSON.stringify(listenerOn ? { enabled: true, port: phonesListener.address().port, token } : { enabled: false }));
    server.emit("request", req, res);
  });
  await new Promise((r) => lanMetro.listen(0, "0.0.0.0", r));
  delete globalThis.__glint;
  delete globalThis.glint;
  const phoneGlint = core.install({ cwd: "/proj" }, { Platform, getDevServer: () => ({ url: `http://${lanIp}:${lanMetro.address().port}/`, bundleLoadedFromServer: true }) });
  phoneGlint("while off");
  await new Promise((r) => setTimeout(r, 500));
  check(phoneEvents.length === 0, "a phone sends nothing while the phones listener is off");
  listenerOn = true;
  phoneGlint("while on");
  await new Promise((r) => setTimeout(r, 6000)); // asks Metro again every 5 s
  check(phoneEvents.some((e) => e.payload?.value === "while on") && phoneEvents.some((e) => e.payload?.value === "while off"), "once it is on, the phone sends with the token it got from Metro (and what it kept meanwhile)");
  check(phoneEvents.every((e) => e.origin.host === "iOS 18.2 device (iPhone)"), "and names itself a device");
  phonesListener.close();
  lanMetro.close();
  phonesListener.closeAllConnections?.();
  lanMetro.closeAllConnections?.();
} else {
  console.log("skip phone on Wi-Fi: no LAN address");
}

server.close();
metroServer.close();
let failed = 0;
for (const [ok, what] of results) {
  if (!ok) failed++;
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
}
if (failed) {
  console.log(JSON.stringify(received, null, 1).slice(0, 6000));
  process.exitCode = 1;
}
process.exit(); // the module's retry timers would keep Node alive
