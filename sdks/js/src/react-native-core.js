// Glint for React Native, in development. It runs inside the app (Hermes or JSC on a simulator,
// an emulator or a phone), not in Node, so it has its own transport and none of the Node SDK.
//
// What it reports with no other code: uncaught errors (ErrorUtils, chained to the handler that
// was there), unhandled promise rejections, console.error and console.warn, failed requests
// (fetch and XMLHttpRequest: network errors, 5xx as errors, 4xx as warnings), and markers sent
// with the global glint(). Stacks are symbolicated by Metro, so frames name your source files.
// Every event says which platform and device sent it.
//
// Loaded two ways, both dev-only: `withGlint()` in metro.config.js appends it to React Native's
// InitializeCore in development bundles (nothing in a release bundle), or
// `import 'glint-sdk/react-native'` in index.js. It never throws into the app.
//
// Where events go: the app reaches glintd the way it reached Metro. Metro on localhost (iOS
// simulator, Android with `adb reverse`) means 127.0.0.1:23600; 10.0.2.2 (Android emulator) means
// 10.0.2.2:23600. A LAN address (a phone on Wi-Fi) means glintd's phones listener, off until
// someone runs `glint devices on`: the app asks Metro (`/glint/devices`, served by withGlint) for
// its port and this session's token, and sends both headers glintd wants there.

import { encode } from "./encode.js";

const SDK = "glint-react-native/0.2.11";
const MAIN_PORT = 23600;
const LAN_PORT = 23601;
const EMULATOR_HOSTS = ["10.0.2.2", "10.0.3.2"];
// Metro's own endpoints: the app's requests to them are tooling, not the app's traffic.
const METRO_TOOLING = /^\/(symbolicate|logs|status|open-stack-frame|open-url|message|hot|reload|inspector|json|debugger-frontend|glint)\b|\.(bundle|map)(\?|$)/;

/** Starts reporting; returns the glint() function. `options`: url, port, token, project, cwd,
    enabled. `deps`: Platform and getDevServer (or scriptURL) from React Native. */
export function install(options = {}, deps = {}) {
  const g = typeof globalThis !== "undefined" ? globalThis : global;
  // eslint-disable-next-line no-undef
  if ((typeof __DEV__ !== "undefined" && !__DEV__) || options.enabled === false) return undefined;
  if (g.__glint && g.__glint.rn) return g.__glint.glint;
  try {
    return setup(g, options || {}, deps || {});
  } catch {
    return undefined; // never break the app
  }
}

function setup(g, options, deps) {
  const metro = metroOrigin(deps);
  const metroHost = hostOf(metro);
  let base = glintUrl(options, metroHost);
  // A phone on Wi-Fi: glintd's phones listener, with its token (asked of Metro).
  const lan = !options.url && !loopback(metroHost) && !EMULATOR_HOSTS.includes(metroHost);
  let auth = lan && options.token ? { token: String(options.token) } : null;
  let asking = false;
  const dev = deviceInfo(deps.Platform, metroHost);
  const run = "rn-" + Date.now().toString(36) + Math.random().toString(36).slice(2, 8);
  const origin = { lang: "js", runtime: "react-native", sdk: SDK, host: dev.label };
  if (g.expo || g.__expo) origin.framework = "expo";
  if (options.cwd) origin.cwd = String(options.cwd);
  const project = options.project || undefined;
  const queue = [];
  const reported = new WeakSet();
  const recent = new Map(); // message → time, for errors that are not objects
  let timer = null;
  let inside = false; // our own console calls and requests are not reported
  let failures = 0;

  const newId = () => "r-" + Date.now().toString(36) + Math.random().toString(36).slice(2, 10);
  const scopes = [];
  const later = (fn, ms) => (typeof g.setTimeout === "function" ? g.setTimeout(fn, ms) : fn());

  // ---- transport
  function push(e) {
    queue.push(e);
    if (queue.length > 500) queue.shift();
    if (!timer) timer = later(flush, 100);
  }

  /** Asks Metro whether the phones listener is on, and for its port and token. */
  function ask(fetch) {
    if (asking || !metro) return;
    asking = true;
    fetch(metro + "glint/devices")
      .then((r) => r.json())
      .then((d) => {
        if (d && d.enabled && d.token && d.port) {
          auth = { token: String(d.token) };
          base = `http://${metroHost.includes(":") ? `[${metroHost}]` : metroHost}:${d.port}`;
          later(flush, 0);
        }
      })
      .catch(() => {})
      .finally(() => {
        asking = false;
      });
  }

  function flush() {
    timer = null;
    if (!queue.length || failures > 20) return;
    const fetch = g.fetch;
    if (typeof fetch !== "function") {
      timer = later(flush, 500); // fetch arrives with InitializeCore
      return;
    }
    if (lan && !auth) {
      // Off for now: keep the newest events (bounded) and ask again in a while.
      ask(fetch);
      if (!timer) timer = later(flush, 5000);
      return;
    }
    // Over Wi-Fi (the phones listener) secrets are replaced before they leave the phone; glintd
    // redacts again before storing. Numbers and booleans stay (token counts).
    const body = JSON.stringify(queue.splice(0), lan ? (k, v) => (k && /pass|pwd|secret|token|api_?key|auth(?!ors?(?![a-z]))|cookie|session|credential|private|dsn|csrf|xsrf/i.test(k) && v !== null && typeof v !== "number" && typeof v !== "boolean" ? "[redacted]" : v) : undefined);
    const headers = { "content-type": "application/json" };
    if (auth) {
      headers["x-glint"] = "1";
      headers["x-glint-token"] = auth.token;
    }
    try {
      fetch(base + "/v1/events", { method: "POST", headers, body }).then(
        (r) => {
          failures = 0;
          if (r && r.status === 401 && lan) auth = null; // turned off and on again: a new token
        },
        () => {
          failures++; // glintd is down or out of reach: drop
          if (lan) auth = null;
        },
      );
    } catch {
      failures++;
    }
  }

  /** Queues one event; `at` is the origin's place, or a promise of it (symbolication). */
  function send(kind, payload, meta, at, fixedId) {
    const id = fixedId || newId();
    try {
      const e = { id, ts: new Date().toISOString(), run, kind, payload, origin: { ...origin } };
      const parent = scopes[scopes.length - 1];
      if (parent && parent !== id) e.parent = parent;
      if (project) e.project = project;
      if (meta && Object.keys(meta).length) e.meta = meta;
      const place = (where) => {
        if (where) for (const k of ["file", "line", "col", "fn"]) if (where[k] !== undefined) e.origin[k] = where[k];
        push(e);
      };
      if (at && typeof at.then === "function") at.then(place, () => place(undefined));
      else place(at);
    } catch {
      // never break the app
    }
    return id;
  }

  // ---- stacks: Hermes "    at fn (url:1:2)" or "at fn (address at url:1:2)", JSC "fn@url:1:2"
  function parse(stack) {
    const out = [];
    for (const line of String(stack || "").split("\n")) {
      const m = line.match(/^\s*at (?:(.+?) \()?(?:address at )?(.+?):(\d+):(\d+)\)?$/) || line.match(/^(.*?)@(.+?):(\d+):(\d+)$/);
      if (m) out.push({ methodName: m[1] || undefined, file: m[2], lineNumber: +m[3], column: +m[4] });
    }
    return out;
  }

  /** Metro maps bundle positions to source files; without Metro the bundle positions stay. */
  function symbolicate(raw) {
    const plain = () => raw.map((f) => ({ fn: f.methodName, file: f.file, line: f.lineNumber, col: f.column }));
    if (!metro || !raw.length || typeof g.fetch !== "function") return Promise.resolve(plain());
    const ask = g
      .fetch(metro + "symbolicate", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ stack: raw }) })
      .then((r) => r.json())
      .then((r) =>
        (r && Array.isArray(r.stack) ? r.stack : []).map((f) => ({
          fn: f.methodName || undefined,
          file: f.file,
          line: f.lineNumber,
          col: f.column,
          vendor: f.collapse || /[\\/]node_modules[\\/]/.test(String(f.file)) || undefined,
        })),
      );
    const timeout = new Promise((resolve) => later(() => resolve(null), 3000));
    return Promise.race([ask, timeout]).then((fr) => (fr && fr.length ? fr : plain()), plain);
  }

  // The caller of glint(): `depth` frames up from site(). Markers are symbolicated one by one.
  const sites = new Map();
  function site(depth = 2) {
    const f = parse(new Error().stack)[depth];
    if (!f) return undefined;
    const key = `${f.file}:${f.lineNumber}:${f.column}`;
    if (!sites.has(key)) {
      if (sites.size > 200) sites.clear();
      sites.set(
        key,
        symbolicate([f]).then((fr) => (fr[0] ? { file: fr[0].file, line: fr[0].line, col: fr[0].col, fn: fr[0].fn } : undefined)),
      );
    }
    return sites.get(key);
  }

  function seen(err) {
    if (err && typeof err === "object") {
      if (reported.has(err)) return true;
      reported.add(err);
      return false;
    }
    const key = String(err);
    const now = Date.now();
    const was = recent.get(key);
    recent.set(key, now);
    if (recent.size > 100) recent.delete(recent.keys().next().value);
    return was !== undefined && now - was < 2000;
  }

  function asError(err) {
    if (err instanceof Error) return err;
    if (err && typeof err === "object" && typeof err.message === "string") return err;
    const e = new Error(typeof err === "string" ? err : safeJson(err));
    e.name = "Error";
    e.stack = ""; // its own stack would point here
    return e;
  }

  /** Reports an error; resolves once it is queued. */
  function exception(err, label, level) {
    const e = asError(err);
    const cls = String(e.name || (e.constructor && e.constructor.name) || "Error");
    const meta = {};
    if (label) meta.label = label;
    if (level) meta.level = level;
    if (typeof e.componentStack === "string" && e.componentStack) meta.component_stack = e.componentStack.slice(0, 4000);
    const located = symbolicate(parse(e.stack));
    const id = newId();
    const payload = { class: cls, message: String(e.message || "") };
    const cause = e.cause !== undefined && e.cause !== e ? asError(e.cause) : null;
    const causeFrames = cause ? symbolicate(parse(cause.stack)) : Promise.resolve([]);
    const done = Promise.all([located, causeFrames]).then(([frames, cframes]) => {
      if (frames.length) payload.frames = frames;
      if (cause) {
        payload.cause = { class: String(cause.name || "Error"), message: String(cause.message || "") };
        if (cframes.length) payload.cause.frames = cframes;
      }
      const top = frames.find((f) => !f.vendor) || frames[0];
      return top ? { file: top.file, line: top.line, col: top.col, fn: top.fn } : undefined;
    });
    send("core.exception", payload, meta, done, id);
    return id;
  }

  // ---- uncaught errors: ErrorUtils, chained, and kept on top when someone sets a new handler
  const EU = g.ErrorUtils;
  if (EU && typeof EU.setGlobalHandler === "function" && typeof EU.getGlobalHandler === "function") {
    const set = EU.setGlobalHandler;
    const wrap = (next) => {
      if (next && next.__glint) return next;
      const handler = function (err, isFatal) {
        try {
          if (!seen(err)) {
            exception(err, isFatal ? "fatal" : "uncaught", isFatal ? "fatal" : undefined);
            if (isFatal) flush();
          }
        } catch {
          // ignore
        }
        if (typeof next === "function") return next.call(this, err, isFatal);
      };
      handler.__glint = true;
      return handler;
    };
    set.call(EU, wrap(EU.getGlobalHandler()));
    EU.setGlobalHandler = function (h) {
      return set.call(EU, wrap(h));
    };
  }

  // ---- console: errors (React's render errors and unhandled rejections come this way too)
  function short(a) {
    if (typeof a === "string") return a;
    if (a instanceof Error) return `${a.name}: ${a.message}`;
    const s = safeJson(a);
    return s.length > 300 ? s.slice(0, 300) + "…" : s;
  }
  function format(args) {
    if (typeof args[0] !== "string" || !/%[sdifoOc]/.test(args[0])) return args.map(short).join(" ");
    let i = 1;
    const head = args[0].replace(/%[sdifoOc]/g, (m) => (m === "%c" ? (i++, "") : i < args.length ? short(args[i++]) : m));
    return [head, ...args.slice(i).map(short)].join(" ");
  }
  const REJECTION = /^(Uncaught \(in promise|Possible unhandled promise rejection)/i;
  function onConsole(level, args) {
    const err = args.find((a) => a instanceof Error || (a && typeof a === "object" && typeof a.stack === "string" && typeof a.message === "string"));
    if (err) {
      if (seen(err)) return;
      if (REJECTION.test(String(err.message))) {
        const reason = err.cause !== undefined ? err.cause : err;
        if (reason !== err && seen(reason)) return;
        exception(reason, "unhandled rejection");
      } else {
        exception(err, `console.${level}`, level === "warn" ? "warn" : undefined);
      }
      return;
    }
    const msg = format(args);
    if (REJECTION.test(msg)) {
      // Older React Native: a warning that carries the reason and its stack as text.
      const lines = msg.split("\n");
      const head = (lines[1] || lines[0]).trim();
      const m = head.match(/^([A-Za-z_$][\w$]*(?:Error|Exception)?): (.*)$/);
      const e = new Error(m ? m[2] : head);
      e.name = m ? m[1] : "Error";
      e.stack = lines.slice(2).join("\n");
      if (seen(head)) return;
      exception(e, "unhandled rejection");
      return;
    }
    send("core.log", { message: msg.slice(0, 4000) }, { level, label: `console.${level}` }, site(3));
  }
  const con = g.console;
  if (con) {
    for (const level of ["error", "warn"]) {
      const orig = con[level];
      if (typeof orig !== "function") continue;
      con[level] = function (...args) {
        if (!inside) {
          inside = true;
          try {
            onConsole(level, args);
          } catch {
            // ignore
          } finally {
            inside = false;
          }
        }
        return orig.apply(this, args);
      };
    }
  }

  // ---- failed requests: fetch is built on XMLHttpRequest in React Native, so one patch sees both
  const ownRequest = (url) => {
    if (url.startsWith(base + "/")) return true;
    if (metro && url.startsWith(metro)) return METRO_TOOLING.test("/" + url.slice(metro.length));
    return false;
  };
  function request(method, url, status, ms, error, at) {
    const level = error || status >= 500 ? "error" : "warn";
    const what = error ? `failed: ${error}` : `→ ${status}`;
    send("core.log", { message: `${method} ${url} ${what}`, fields: { method, url, status: status || null, duration_ms: Math.round(ms) } }, { level, label: "request" }, at);
  }
  const XHR = g.XMLHttpRequest;
  if (XHR && XHR.prototype && !XHR.prototype.__glint) {
    const open = XHR.prototype.open;
    const sendX = XHR.prototype.send;
    XHR.prototype.__glint = true;
    XHR.prototype.open = function (method, url, ...rest) {
      try {
        const u = String(url);
        this.__glintInfo = ownRequest(u) ? null : { method: String(method).toUpperCase(), url: u };
      } catch {
        // ignore
      }
      return open.call(this, method, url, ...rest);
    };
    XHR.prototype.send = function (...args) {
      const info = this.__glintInfo;
      if (info && typeof this.addEventListener === "function") {
        const t = Date.now();
        let failed = null;
        const stack = new Error().stack; // symbolicated only if the request fails
        const at = () => symbolicate(parse(stack)).then((fr) => {
          const top = fr.find((f) => !f.vendor);
          return top ? { file: top.file, line: top.line, col: top.col, fn: top.fn } : undefined;
        });
        const note = (why) => () => (failed = why);
        this.addEventListener("error", note("network error"));
        this.addEventListener("timeout", note("timeout"));
        this.addEventListener("abort", note("aborted"));
        this.addEventListener("loadend", () => {
          try {
            if (failed === "aborted") return;
            if (failed || this.status === 0) request(info.method, info.url, 0, Date.now() - t, failed || "network error", at());
            else if (this.status >= 400) request(info.method, info.url, this.status, Date.now() - t, undefined, at());
          } catch {
            // ignore
          }
        });
      }
      return sendX.apply(this, args);
    };
  }

  // ---- markers
  function entry(ids) {
    const update = (change) => {
      ids.forEach((target) => send("core.update", { target, ...change }, {}, undefined));
      return e;
    };
    const e = {
      label: (label) => update({ meta: { label: String(label) } }),
      color: (color) => update({ meta: { color: String(color) } }),
      small: () => update({ meta: { size: "sm" } }),
      large: () => update({ meta: { size: "lg" } }),
      hide: () => update({ hidden: true }),
      remove: () => update({ removed: true }),
    };
    for (const c of ["gray", "green", "orange", "red", "blue", "purple"]) e[c] = () => e.color(c);
    return e;
  }
  const value = (v) => {
    try {
      return encode(v);
    } catch {
      return "[unreadable]";
    }
  };
  function glint(...values) {
    const at = site();
    return entry(values.map((v) => (v instanceof Error ? exception(v) : send("core.value", { value: value(v) }, {}, at))));
  }
  glint.log = (message, fields, level = "info") =>
    entry([send("core.log", fields === undefined ? { message: String(message) } : { message: String(message), fields: value(fields) }, { level }, site())]);
  glint.exception = (err) => entry([exception(err)]);
  glint.table = (rows, columns) =>
    entry([send("core.table", columns ? { rows: value(Array.from(rows || [])), columns: Array.from(columns, String) } : { rows: value(Array.from(rows || [])) }, {}, site())]);
  glint.send = (kind, payload, meta) => entry([send(String(kind), value(payload), meta ? value(meta) : {}, site())]);
  /** Times fn (sync or async); what it sends meanwhile nests under the measure. */
  glint.measure = (name, fn) => {
    const id = newId();
    const at = site();
    const t = Date.now();
    const done = () => send("core.measure", { name: String(name), duration_ms: Date.now() - t }, {}, at, id);
    scopes.push(id);
    let result;
    try {
      result = fn();
    } finally {
      scopes.pop();
    }
    if (result && typeof result.then === "function") return result.finally(done);
    done();
    return result;
  };
  glint.flush = flush;

  g.__glint = { rn: true, run, url: () => base, device: dev, glint, flush };
  if (typeof g.glint === "undefined") g.glint = glint;
  send("core.log", { message: `app started on ${dev.label}`, fields: { platform: dev.platform, os_version: dev.version, device: dev.model || null, emulator: dev.emulator, metro: metro || null, glint: base } }, { label: "app" }, undefined);
  return glint;
}

function safeJson(v) {
  try {
    const s = JSON.stringify(encode(v));
    return s === undefined ? String(v) : s;
  } catch {
    return String(v);
  }
}

/** Metro's address with a trailing slash, from React Native's dev server info. */
function metroOrigin(deps) {
  try {
    if (typeof deps.getDevServer === "function") {
      const d = deps.getDevServer();
      if (d && d.bundleLoadedFromServer !== false && d.url) return String(d.url).replace(/\/?$/, "/");
    }
    const m = String(deps.scriptURL || "").match(/^https?:\/\/[^/]+\//);
    if (m) return m[0];
  } catch {
    // ignore
  }
  return null;
}

function hostOf(url) {
  const m = String(url || "").match(/^https?:\/\/(\[[^\]]+\]|[^/:]+)/);
  return m ? m[1].replace(/^\[|\]$/g, "") : null;
}

const loopback = (h) => !h || h === "localhost" || h === "::1" || /^127\./.test(h);

/** Where glintd is, as seen from this device. */
export function glintUrl(options, metroHost) {
  if (options.url) return String(options.url).replace(/\/+$/, "");
  const port = options.port || MAIN_PORT;
  if (loopback(metroHost)) return `http://127.0.0.1:${port}`;
  if (EMULATOR_HOSTS.includes(metroHost)) return `http://${metroHost}:${port}`;
  const host = metroHost.includes(":") ? `[${metroHost}]` : metroHost;
  return `http://${host}:${options.lanPort || LAN_PORT}`;
}

/** Platform, OS version, model and whether it is a simulator, from React Native's Platform. */
export function deviceInfo(Platform, metroHost) {
  const P = Platform || {};
  const c = P.constants || {};
  const platform = String(P.OS || "unknown");
  let version = String(c.Release || c.osVersion || P.Version || "");
  let model;
  let emulator;
  let name = platform;
  if (platform === "ios") {
    name = "iOS";
    model = P.isPad ? "iPad" : c.interfaceIdiom === "tv" || P.isTV ? "Apple TV" : "iPhone";
    // A simulator shares the Mac's network; a phone loads the bundle over Wi-Fi.
    emulator = loopback(metroHost);
  } else if (platform === "android") {
    name = "Android";
    model = c.Model || c.Brand || undefined;
    emulator = /generic|emulator|sdk_gphone|ranchu|goldfish|vbox|genymotion/i.test(`${c.Fingerprint || ""} ${c.Model || ""}`) || EMULATOR_HOSTS.includes(metroHost);
  }
  const kind = platform === "ios" ? (emulator ? "simulator" : "device") : platform === "android" ? (emulator ? "emulator" : "device") : "";
  const label = [name, version, kind].filter(Boolean).join(" ") + (model ? ` (${model})` : "");
  return { platform, version, model, emulator: !!emulator, label };
}
