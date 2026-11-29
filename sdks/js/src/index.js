// Glint SDK for JavaScript and TypeScript (Node >= 18; browsers with fetch).
//
//   import glint from "glint-sdk";
//   glint(order).label("before save").orange();
//   glint.log("user signed in", { userId: 7 }, "info");
//
// Contract: spec/conformance/README.md. Never throws into your program, never blocks it.

import { encode, typeName } from "./encode.js";
import { attachVars } from "./locals.js";

export const VERSION = "0.2.11";
const SDK = `glint-js/${VERSION}`;
const DEFAULT_URL = "http://127.0.0.1:23600";
// Inside a container 127.0.0.1 is the container itself; Docker Desktop (and `host-gateway` on
// Linux) names the host machine host.docker.internal.
const CONTAINER_URL = "http://host.docker.internal:23600";
const TIMEOUT_MS = 2000;

// Sent to another machine (a container to its host, GLINT_URL elsewhere), events leave this one
// with secrets already replaced; glintd redacts again before storing. Numbers and booleans stay
// (token counts of an LLM call).
const SECRET_KEY = /pass|pwd|secret|token|api_?key|auth(?!ors?(?![a-z]))|cookie|session|credential|private|dsn|csrf|xsrf/i;
const LOOPBACK = /^(localhost|127\.\d+\.\d+\.\d+|\[::1\])$/i;
export function scrubReplacer(key, value) {
  return key && SECRET_KEY.test(key) && value !== null && typeof value !== "number" && typeof value !== "boolean" ? "[redacted]" : value;
}
function remoteUrl(url) {
  try {
    return !LOOPBACK.test(new URL(url).hostname);
  } catch {
    return true;
  }
}
function encodeBatch(batch, url) {
  return JSON.stringify(batch, remoteUrl(url) ? scrubReplacer : undefined);
}
// Node only: glintd is on this machine, so connecting takes a millisecond or is refused at once;
// when it does not, glintd is stalled and the send is given up. After a request is written, a
// pending answer keeps the process alive at most GRACE_MS: a stalled glintd never holds up exit.
const CONNECT_MS = 300;
const GRACE_MS = 250;
const RETRY_AFTER_MS = 5000;
const MAX_QUEUE = 10_000;
const COLORS = ["gray", "green", "orange", "red", "blue", "purple"];

const env = (k) => (typeof process !== "undefined" && process.env ? process.env[k] : undefined);
const SDK_DIR = new URL(".", import.meta.url).href;

// node:http for sends in Node (postNode); absent elsewhere, where fetch is used.
let nodeHttp = null;
try {
  if (typeof process !== "undefined" && process.versions && process.versions.node) {
    const name = "node:http"; // a variable keeps bundlers for the browser from resolving it
    nodeHttp = await import(name);
  }
} catch {
  // not Node
}

const config = {
  url: env("GLINT_URL") || DEFAULT_URL,
  enabled: isEnabled(),
  project: env("GLINT_PROJECT"),
  // "container:host" pairs, comma separated; glintd rewrites file paths with it.
  pathMap: env("GLINT_PATH_MAP"),
  // More origin fields for every event, set by integrations (Electron: which process this is).
  origin: {},
};

// No GLINT_URL and running in a container: send to the host. Synchronous where Node offers its
// built-in modules synchronously (getBuiltinModule), else decided before the first send.
if (!env("GLINT_URL") && typeof process !== "undefined" && process.versions && process.versions.node) {
  const fromFs = (fs) => {
    try {
      if (inContainer(fs)) config.url = CONTAINER_URL;
    } catch {
      // not worth failing over
    }
  };
  if (typeof process.getBuiltinModule === "function") fromFs(process.getBuiltinModule("node:fs"));
  else {
    const name = "node:fs"; // a variable keeps bundlers for the browser from resolving it
    import(name).then(fromFs, () => {});
  }
}

function inContainer(fs) {
  if (fs.existsSync("/.dockerenv") || fs.existsSync("/run/.containerenv")) return true;
  try {
    return /docker|kubepods|containerd|libpod/.test(fs.readFileSync("/proc/1/cgroup", "utf8"));
  } catch {
    return false;
  }
}

/** Whether the SDK sends anything here (GLINT_ENABLED, else on outside production). */
export function enabled() {
  return config.enabled;
}

function isEnabled() {
  const v = (env("GLINT_ENABLED") || "").toLowerCase();
  if (v === "0" || v === "false" || v === "off") return false;
  if (v === "1" || v === "true" || v === "on") return true;
  // Off by default when any of these names production: the same names and values in every SDK
  // (spec/conformance/README.md, rule 6), plus NODE_ENV.
  return !["NODE_ENV", "APP_ENV", "ENV", "ENVIRONMENT"].some((k) => ["production", "prod", "live"].includes((env(k) || "").trim().toLowerCase()));
}

// ---------------------------------------------------------------- ids

const B32 = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
function ulid() {
  let t = Date.now();
  let time = "";
  for (let i = 0; i < 10; i++) {
    time = B32[t % 32] + time;
    t = Math.floor(t / 32);
  }
  const rnd = new Uint8Array(16);
  if (globalThis.crypto && globalThis.crypto.getRandomValues) globalThis.crypto.getRandomValues(rnd);
  else for (let i = 0; i < 16; i++) rnd[i] = Math.floor(Math.random() * 256);
  let r = "";
  for (let i = 0; i < 16; i++) r += B32[rnd[i] % 32];
  return time + r;
}

// One run per process; a test runner shares its run with the processes it starts (src/tests.js).
const RUN = (typeof process !== "undefined" && process.env && String(process.env.GLINT_RUN || "").trim().slice(0, 100)) || `js-${ulid()}`;

// ---------------------------------------------------------------- call site

/** Parses V8 / SpiderMonkey / JSC stack lines into frames. */
export function parseStack(stack) {
  const frames = [];
  for (const raw of String(stack || "").split("\n")) {
    const line = raw.trim();
    let m = line.match(/^at (?:(.*?) \()?(.*?):(\d+):(\d+)\)?$/); // V8
    if (!m) {
      const f = line.match(/^(.*?)@(.*?):(\d+):(\d+)$/); // Firefox / Safari
      if (f) m = [f[0], f[1], f[2], f[3], f[4]];
    }
    if (!m) continue;
    const file = toPath(m[2]);
    frames.push({
      file,
      line: Number(m[3]),
      col: Number(m[4]),
      fn: m[1] || undefined,
      vendor: /node_modules|^node:|^internal\//.test(file) || undefined,
    });
  }
  return frames;
}

function toPath(f) {
  if (f.startsWith("file://")) {
    try {
      return decodeURIComponent(new URL(f).pathname);
    } catch {
      return f;
    }
  }
  return f.replace(/^async /, "");
}

const SDK_PATH = toPath(SDK_DIR);

// ---------------------------------------------------------------- choosing the frame

/* An app that wraps fetch, http.request or a logger in a function that only passes its arguments
   on (a request ledger, a retry or auth helper, a test double) would otherwise put every event on
   that wrapper's line. Such frames are skipped: their source line hands the same arguments to
   another function (`real.apply(this, args)`, `.call(this, …)`, `Reflect.apply(…)`, `fn(...args)`),
   or the function is named in GLINT_ORIGIN_SKIP (comma separated: `ledgered,withRetry`). The
   frames below the chosen one are kept in origin.stack, so callers across modules stay visible. */
const FORWARDS = /\.(?:apply|call)\s*\(\s*(?:this|null|undefined|\w+)\s*[,)]|\bReflect\.apply\s*\(|\(\s*\.\.\.\s*(?:args|arguments|rest|params|a)\s*\)|\(\s*this\s*,\s*arguments\s*\)/;
const STACK_KEEP = 5;
const sources = new Map();
let nodeFs = null;
try {
  if (typeof process !== "undefined" && typeof process.getBuiltinModule === "function") nodeFs = process.getBuiltinModule("node:fs");
} catch {
  // no fs: names only
}

function skipNames() {
  const v = env("GLINT_ORIGIN_SKIP") || "";
  return v ? v.split(",").map((x) => x.trim()).filter(Boolean) : [];
}

/** The source line of a frame, from a small cache; null when it cannot be read. */
function sourceLine(file, line) {
  if (!nodeFs || !file || !file.startsWith("/") || !line) return null;
  let lines = sources.get(file);
  if (lines === undefined) {
    lines = null;
    try {
      if (nodeFs.statSync(file).size < 2_000_000) lines = nodeFs.readFileSync(file, "utf8").split("\n");
    } catch {
      // gone, or not a file
    }
    if (sources.size > 300) sources.clear();
    sources.set(file, lines);
  }
  return lines ? lines[line - 1] || null : null;
}

/** Whether a frame only passes its call on: its function is named in GLINT_ORIGIN_SKIP, or its
    line forwards the arguments it got. */
export function forwards(frame, names = skipNames(), read = sourceLine) {
  const fn = frame.fn || "";
  const short = fn.split(".").pop().replace(/^async /, "");
  if (names.length && (names.includes(fn) || names.includes(short))) return true;
  const src = read(frame.file, frame.line);
  return !!src && FORWARDS.test(src);
}

/** Picks the frame an event belongs to among candidates (outermost last): the first one that does
    not just forward its call, never skipping the last candidate. With the callers after it. */
export function pickFrame(frames, names = skipNames(), read = sourceLine) {
  let i = 0;
  while (i < frames.length - 1 && forwards(frames[i], names, read)) i++;
  const f = frames[i];
  if (!f) return {};
  const site = { file: f.file, line: f.line, col: f.col, fn: f.fn };
  const rest = frames.slice(i + 1, i + 1 + STACK_KEEP).map((x) => ({ file: x.file, line: x.line, fn: x.fn }));
  if (rest.length) site.stack = rest;
  return site;
}

const isShim = (f) => f.includes("/sdks/global/") || f.endsWith("global.mjs");

/** Where glint() was called: the first frame outside the SDK and the wrappers that forward to it. */
function callSite() {
  return pickFrame(parseStack(new Error().stack).filter((f) => f.file && !f.file.startsWith(SDK_PATH) && !isShim(f.file)));
}

/** The app's own code an event came from (frameworks: requests, SQL, logs): outside node_modules,
    Node itself and Glint, past wrappers that only forward. */
function appSite(stack = new Error().stack) {
  const frames = parseStack(stack).filter((x) => x.file && !x.vendor && !x.file.startsWith(SDK_PATH) && !x.file.startsWith("node:") && !isShim(x.file));
  return pickFrame(frames);
}

function origin(withStack, placed) {
  // An event placed by its sender (site given to emit) needs no stack walk here.
  const site = placed ? {} : callSite();
  const o = { lang: "js", sdk: SDK };
  if (typeof process !== "undefined" && process.versions && process.versions.node) {
    o.runtime = `node ${process.versions.node}`;
    o.pid = process.pid;
    try {
      o.cwd = process.cwd();
    } catch {
      // cwd can vanish; not worth failing over.
    }
  } else if (typeof navigator !== "undefined") {
    o.runtime = navigator.userAgent;
  }
  if (config.pathMap) o.path_map = config.pathMap;
  Object.assign(o, config.origin);
  if (site.file) o.file = site.file;
  if (site.line) o.line = site.line;
  if (site.col) o.col = site.col;
  if (site.fn) o.fn = site.fn;
  if (withStack && site.stack) o.stack = site.stack;
  return o;
}

// ---------------------------------------------------------------- transport

const queue = [];
const inFlight = new Set();
// Batches sent but not answered yet. A process that crashes right away (a throw at the top of an
// ES module runs the send first) would lose them; flushSync sends them again, and glintd keeps
// the first copy of each id.
const unanswered = new Set();
let scheduled = false;
let downUntil = 0;
let dropped = 0;
let warned = false;

function goDown() {
  downUntil = Date.now() + RETRY_AFTER_MS;
  if (warned) return;
  warned = true;
  // Node only: one line on stderr. Browsers stay quiet; the console is the user's.
  try {
    if (typeof process !== "undefined" && process.stderr && process.stderr.write) {
      process.stderr.write(`glint: cannot reach ${config.url}; events are dropped until it answers\n`);
    }
  } catch {
    // ignore
  }
}

// Called once, when this process first has something to send (global.mjs adds its signal
// handlers then, so a process that never uses Glint keeps Node's own Ctrl-C behaviour).
const firstQueued = [];
function onFirstQueued(fn) {
  firstQueued.push(fn);
}

function enqueue(envelope) {
  while (firstQueued.length) {
    try {
      firstQueued.shift()();
    } catch {
      // never hurts the host program
    }
  }
  if (queue.length >= MAX_QUEUE) {
    queue.shift();
    dropped++;
  }
  queue.push(envelope);
  if (!scheduled) {
    scheduled = true;
    // Everything a synchronous block sends goes out in one request.
    queueMicrotask(drain);
  }
}

function drain() {
  scheduled = false;
  if (!queue.length) return;
  const batch = queue.splice(0, queue.length);
  if (Date.now() < downUntil) {
    dropped += batch.length;
    return;
  }
  if (dropped) {
    batch[0].meta = { ...batch[0].meta, dropped };
    dropped = 0;
  }
  let p;
  const url = `${config.url.replace(/\/$/, "")}/v1/events`;
  try {
    const body = encodeBatch(batch, url);
    p = nodeHttp && url.startsWith("http:") ? postNode(url, body) : fetch(url, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body,
      keepalive: typeof window !== "undefined",
      signal: typeof AbortSignal !== "undefined" && AbortSignal.timeout ? AbortSignal.timeout(TIMEOUT_MS) : undefined,
    })
      .then((res) => {
        if (!res.ok && res.status >= 500) goDown();
        return res.body && res.body.cancel ? res.body.cancel() : undefined;
      })
      .catch(goDown);
  } catch {
    goDown();
    return;
  }
  inFlight.add(p);
  unanswered.add(batch);
  p.finally(() => {
    inFlight.delete(p);
    unanswered.delete(batch);
  });
}

/** One POST with node:http, bounded by CONNECT_MS, GRACE_MS and TIMEOUT_MS; never rejects. */
function postNode(url, body) {
  return new Promise((resolve) => {
    let settled = false;
    let req;
    const timers = [];
    const later = (ms, fn) => {
      const t = setTimeout(fn, ms);
      if (t.unref) t.unref();
      timers.push(t);
    };
    const finish = (ok) => {
      if (settled) return;
      settled = true;
      for (const t of timers) clearTimeout(t);
      if (!ok) goDown();
      resolve();
    };
    const giveUp = () => {
      try {
        req.destroy();
      } catch {
        // ignore
      }
      finish(false);
    };
    try {
      req = nodeHttp.request(url, {
        method: "POST",
        agent: false,
        headers: { "content-type": "application/json", "content-length": Buffer.byteLength(body) },
      });
      req.on("socket", (sock) => {
        if (sock.connecting) {
          later(CONNECT_MS, () => sock.connecting && giveUp());
        }
        req.on("finish", () => later(GRACE_MS, () => sock.unref && sock.unref()));
      });
      req.on("response", (res) => {
        res.on("end", () => finish(res.statusCode < 500));
        res.on("error", () => finish(false));
        res.resume();
      });
      req.on("error", () => finish(false));
      later(TIMEOUT_MS, giveUp);
      req.end(body);
    } catch {
      finish(false);
    }
  });
}

// ---------------------------------------------------------------- envelopes

/* Nesting: everything sent inside glint.measure(name, fn) has that measure as its parent, so a
   run reads as a call tree. In Node the measure follows fn across awaits (AsyncLocalStorage);
   elsewhere only fn's synchronous part is nested. */
let scope = null;
try {
  const { AsyncLocalStorage } = await import("node:async_hooks");
  scope = new AsyncLocalStorage();
} catch {
  // not Node: a plain stack below
}
// Node's require, for flushSync's child process; absent elsewhere.
let nodeRequire = null;
try {
  const { createRequire } = await import("node:module");
  nodeRequire = createRequire(import.meta.url);
} catch {
  // not Node
}

/* The store is { run?, parent? }: framework integrations (src/frameworks.js) give each request a
   run of its own and a root event to nest under. */
const stack = [];
const current = () => (scope ? scope.getStore() : stack[stack.length - 1]) || {};
const currentParent = () => current().parent;
function within(id, fn) {
  return withContext({ ...current(), parent: id }, fn);
}
function withContext(ctx, fn) {
  if (scope) return scope.run(ctx, fn);
  stack.push(ctx);
  try {
    return fn();
  } finally {
    stack.pop();
  }
}

function emit(kind, payload, meta, fixedId, site) {
  if (!config.enabled) return null;
  try {
    const id = fixedId || ulid();
    const o = origin(kind === "core.log", !!site);
    if (site) {
      for (const k of ["file", "line", "col", "fn", "stack"]) delete o[k];
      Object.assign(o, site);
    }
    const e = { id, ts: new Date().toISOString(), run: current().run || RUN, kind, payload, origin: o };
    const parent = currentParent();
    if (parent && parent !== id) e.parent = parent;
    if (meta && Object.keys(meta).length) e.meta = meta;
    if (config.project) e.project = config.project;
    enqueue(e);
    // A framework integration's request and the phase running now (src/frameworks.js).
    const ctx = current();
    if (ctx.stats) ctx.stats.events++;
    if (ctx.phase) ctx.phase.events++;
    return id;
  } catch {
    return null; // never let a debugging aid break the program
  }
}

/** Handle for events just sent; its methods change how they are shown. */
export class Entry {
  constructor(ids) {
    this.ids = ids.filter(Boolean);
  }
  #update(change) {
    for (const target of this.ids) emit("core.update", { target, ...change });
    return this;
  }
  label(label) {
    return this.#update({ meta: { label: String(label) } });
  }
  color(color) {
    return COLORS.includes(color) ? this.#update({ meta: { color } }) : this;
  }
  gray() { return this.color("gray"); }
  green() { return this.color("green"); }
  orange() { return this.color("orange"); }
  red() { return this.color("red"); }
  blue() { return this.color("blue"); }
  purple() { return this.color("purple"); }
  small() { return this.#update({ meta: { size: "sm" } }); }
  large() { return this.#update({ meta: { size: "lg" } }); }
  hide() { return this.#update({ hidden: true }); }
  remove() { return this.#update({ removed: true }); }
}

function valuePayload(v) {
  const p = { value: encode(v) };
  const t = typeName(v);
  if (t) p.type = t;
  return p;
}

function exceptionPayload(err, depth = 0) {
  if (!(err instanceof Error)) {
    return { class: typeof err, message: String(err), frames: [] };
  }
  const p = {
    class: err.name || (err.constructor && err.constructor.name) || "Error",
    message: err.message,
    frames: parseStack(err.stack),
  };
  attachVars(err, p.frames, toPath);
  if (err.cause instanceof Error && depth < 5) p.cause = exceptionPayload(err.cause, depth + 1);
  return p;
}

/** Sends each value as its own event; an Error becomes an exception (as glint.exception). */
export function glint(...values) {
  return new Entry(values.map((v) => (v instanceof Error ? emit("core.exception", exceptionPayload(v)) : emit("core.value", valuePayload(v)))));
}

glint.log = (message, fields, level = "info") => {
  const p = { message: String(message) };
  if (fields !== undefined && fields !== null) p.fields = encode(fields);
  return new Entry([emit("core.log", p, { level })]);
};

glint.table = (rows, columns) => {
  const p = { rows: encode(Array.from(rows || [])) };
  if (columns) p.columns = Array.from(columns, String);
  return new Entry([emit("core.table", p)]);
};

glint.exception = (err) => new Entry([emit("core.exception", exceptionPayload(err))]);

/** An error nobody caught (the global shim's handlers): placed at the app's frame that threw,
    not at the handler that reports it, so different crashes stay different problems. */
function uncaught(err, label) {
  const p = exceptionPayload(err instanceof Error ? err : new Error(String(err)));
  const f = p.frames.find((x) => x.file && !x.vendor && !x.file.startsWith("node:") && !x.file.startsWith(SDK_PATH)) || p.frames[0];
  return emit("core.exception", p, label ? { label } : undefined, undefined, f ? { file: f.file, line: f.line, col: f.col, fn: f.fn } : {});
}

glint.measure = (name, fn) => {
  const now = () => (typeof performance !== "undefined" ? performance.now() : Date.now());
  const start = now();
  // The id is chosen up front so that what fn sends can name the measure as its parent.
  const id = config.enabled ? ulid() : null;
  const done = () => emit("core.measure", { name: String(name), duration_ms: Math.round((now() - start) * 1000) / 1000 }, undefined, id);
  const result = id ? within(id, fn) : fn();
  if (result && typeof result.then === "function") {
    return result.finally(done);
  }
  done();
  return result;
};

glint.send = (kind, payload, meta) => new Entry([emit(String(kind), encode(payload), meta ? encode(meta) : undefined)]);

/** Thrown by `glint.pause()` when someone answers the pause with "stop". */
export class GlintStop extends Error {
  constructor() {
    super("glint: stop requested");
    this.name = "GlintStop";
  }
}

/**
 * Waits until someone continues the program from the Glint UI or an agent (MCP
 * `glint_resume`). Resolves with the value they passed, if any. Skipped (resolves at once)
 * when disabled, when Glint is unreachable, and on CI unless GLINT_FORCE_PAUSE=1.
 */
glint.pause = async (reason, { timeoutMs = 300_000 } = {}) => {
  if (!config.enabled) return undefined;
  if (env("CI") && !env("GLINT_FORCE_PAUSE")) return undefined;
  const id = emit("ctl.pause", reason === undefined ? {} : { reason: String(reason) });
  if (!id) return undefined;
  await glint.flush(); // the pause must be stored before we ask about it
  const base = config.url.replace(/\/$/, "");
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    let res;
    try {
      res = await fetch(`${base}/v1/ctl/${encodeURIComponent(id)}?timeout_s=25`, {
        signal: AbortSignal.timeout ? AbortSignal.timeout(30_000) : undefined,
      });
    } catch {
      return undefined; // Glint went away: carry on
    }
    if (res.status === 204) continue;
    if (res.status !== 200) return undefined;
    const answer = await res.json();
    if (answer.action === "stop") throw new GlintStop();
    return answer.value;
  }
  return undefined;
};

/** Resolves once everything queued so far has been sent, or after `timeoutMs`. */
/**
 * Last words of a crashing process: sends what is queued now and waits for it, synchronously (a
 * short-lived child process makes the request), because a crashing process exits before any
 * asynchronous request could finish. Node only; elsewhere it does nothing.
 */
glint.flushSync = (timeoutMs = 1500) => {
  if ((!queue.length && !unanswered.size) || !nodeRequire || typeof process === "undefined") return;
  const batch = [...unanswered].flat().concat(queue.splice(0, queue.length));
  unanswered.clear();
  try {
    const { spawnSync } = nodeRequire("node:child_process");
    const script = `let b="";process.stdin.on("data",d=>b+=d).on("end",()=>fetch(process.argv[1],{method:"POST",headers:{"content-type":"application/json"},body:b}).catch(()=>{}))`;
    const url = `${config.url.replace(/\/$/, "")}/v1/events`;
    spawnSync(process.execPath, ["-e", script, url], {
      input: encodeBatch(batch, url),
      timeout: timeoutMs,
      stdio: ["pipe", "ignore", "ignore"],
      // In Electron, execPath is the app's binary: ELECTRON_RUN_AS_NODE makes it plain Node
      // instead of a second copy of the app. Plain Node ignores the variable.
      env: { ...process.env, NODE_OPTIONS: "", ELECTRON_RUN_AS_NODE: "1" },
    });
  } catch {
    // never fail the crash itself
  }
};

glint.flush = (timeoutMs = TIMEOUT_MS) => {
  drain();
  const all = Promise.allSettled(Array.from(inFlight));
  return Promise.race([all, new Promise((r) => setTimeout(r, timeoutMs).unref?.())]).then(() => undefined);
};

glint.configure = (opts = {}) => {
  if (opts.url) config.url = opts.url;
  if (typeof opts.enabled === "boolean") config.enabled = opts.enabled;
  if (opts.project) config.project = opts.project;
};

/** Envelopes another process made (an Electron renderer), sent with this process's queue. */
function forward(envelopes) {
  if (!config.enabled) return;
  for (const e of envelopes) enqueue(e);
}

/** For framework integrations (src/frameworks.js); not a public API. */
export const internal = {
  RUN,
  config,
  forward,
  uncaught,
  appSite,
  ulid,
  emit,
  current,
  withContext,
  parseStack,
  exceptionPayload,
  encode,
  SDK_PATH,
  onFirstQueued,
};

export default glint;
