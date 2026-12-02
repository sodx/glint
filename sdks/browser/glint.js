/* Glint for the browser, in development. glintd serves this file; add one tag to the page:

     <script src="http://127.0.0.1:23600/v1/browser.js" data-project="shop"></script>

   It reports, with no other code: uncaught errors, unhandled promise rejections, console.error and
   console.warn, failed requests (fetch and XHR: network errors, 5xx as errors, 4xx as warnings) and
   resources that failed to load. window.glint(value) sends values, like the other SDKs, so an agent
   or a developer can place markers in front-end code.

   It never throws into the page, and only talks to glintd, which accepts it from development
   origins (localhost, 127.0.0.1, *.localhost, *.test).

   In an Electron app in development the Node shim runs this file in every renderer by itself
   (sdks/js/src/electron.js) and hands it window.__glintElectron: events then go to the main
   process over IPC instead of to glintd, under a run named after the page.

   Glint's Chrome extension (extension/, ADR 0009 and 0010) runs this file itself in the page's
   world at document_start, after setting window.__glintExtension: events then go to the extension
   as `glint:events` DOM events, not to glintd, the page's trace is announced (`glint:trace`, again
   on `glint:ask`) for the traceparent the extension adds to its requests, and
   console.log, info and debug and every fetch and XHR are sent too, not only warnings, errors and
   failed requests (at most 100 of those per 5 s; `glint:capture` "failures" turns that off). A tag
   with data-transport="event" and data-capture="all" does the same. */
(() => {
  "use strict";
  if (window.__glint) return;
  const me = document.currentScript;
  const src = new URL((me && me.src) || "http://127.0.0.1:23600/v1/browser.js");
  const base = src.origin;
  const electron = window.__glintElectron && typeof window.__glintElectron.send === "function" ? window.__glintElectron : null;
  // The extension's content script listens on the document; the page's own origin never posts.
  const ext = !me && window.__glintExtension && typeof window.__glintExtension === "object" ? window.__glintExtension : null;
  const viaEvent = !electron && (!!ext || (!!me && me.dataset.transport === "event"));
  const bridge = electron || (viaEvent ? { send: (json) => document.dispatchEvent(new CustomEvent("glint:events", { detail: json })) } : null);
  const project = (me && me.dataset.project) || src.searchParams.get("project") || (electron && electron.project) || undefined;
  // One W3C trace per page: its fetch and XHR calls to its own origin carry it as `traceparent`,
  // so the server requests they cause are linked to this page's run (PROTOCOL.md §7.4).
  const hex = (bytes) => {
    const a = new Uint8Array(bytes);
    if (window.crypto && crypto.getRandomValues) crypto.getRandomValues(a);
    else for (let i = 0; i < bytes; i++) a[i] = Math.floor(Math.random() * 256);
    return Array.from(a, (b) => b.toString(16).padStart(2, "0")).join("");
  };
  const given = String((me && me.dataset.trace) || "").toLowerCase();
  const trace = /^[0-9a-f]{32}$/.test(given) && !/^0+$/.test(given) ? given : hex(16);
  if (ext) {
    // Whichever of this and the extension's content script runs first, the trace gets across.
    const tell = () => document.dispatchEvent(new CustomEvent("glint:trace", { detail: trace }));
    document.addEventListener("glint:ask", tell);
    tell();
  }
  const run = (electron && electron.run) || "browser-" + trace;
  // Other origins get the header only when named (`data-trace-origins`): an unknown header makes
  // a cross-origin call need a preflight the API may not allow.
  const traceOrigins = String((me && me.dataset.traceOrigins) || "").split(/[\s,]+/).filter(Boolean);
  const traced = (url) => {
    try {
      const o = new URL(url, location.href).origin;
      return o !== base && (o === location.origin || traceOrigins.includes(o));
    } catch {
      return false;
    }
  };
  const traceparent = () => `00-${trace}-${hex(8)}-01`;
  // data-capture="all": the quiet things too (console.log/info/debug, requests that worked), capped
  // so a chatty page cannot flood Glint; what the cap leaves out is counted in one line.
  let captureAll = !!ext || (!!me && me.dataset.capture === "all");
  const quietWrapped = captureAll;
  if (ext) document.addEventListener("glint:capture", (ev) => (captureAll = ev.detail !== "failures"));
  const CAP = 100, CAP_MS = 5000;
  let capStart = 0, capUsed = 0, capDropped = 0;
  const roomForQuiet = () => {
    const now = Date.now();
    if (now - capStart > CAP_MS) {
      if (capDropped) send("core.log", { message: `Glint left out ${capDropped} console messages and requests (more than ${CAP} in ${CAP_MS / 1000} s)` }, { level: "info", label: "glint" }, {});
      capStart = now;
      capUsed = 0;
      capDropped = 0;
    }
    if (capUsed >= CAP) {
      capDropped++;
      return false;
    }
    capUsed++;
    return true;
  };
  const SDK = "glint-browser/0.4.0";
  const realFetch = window.fetch ? window.fetch.bind(window) : null;
  // Before console.warn is wrapped below, so Glint's own warning is not sent as an event.
  const realWarn = console.warn.bind(console);
  let refused = false;
  const queue = [];
  let timer = null;
  let sending = false; // our own requests are not reported

  function encode(v, depth = 0, seen = new WeakSet()) {
    if (v === null || typeof v === "number" || typeof v === "boolean") return v;
    if (typeof v === "string") return v.length > 10000 ? v.slice(0, 10000) + "…" : v;
    if (typeof v === "undefined") return null;
    if (typeof v === "bigint") return String(v);
    if (typeof v === "function") return `ƒ ${v.name || "anonymous"}()`;
    if (typeof v === "symbol") return String(v);
    if (v instanceof Error) return { class: v.name, message: v.message, stack: String(v.stack || "") };
    if (typeof Element !== "undefined" && v instanceof Element) {
      return `<${v.tagName.toLowerCase()}${v.id ? "#" + v.id : ""}${v.className && typeof v.className === "string" ? "." + v.className.trim().split(/\s+/).join(".") : ""}>`;
    }
    if (seen.has(v)) return { $ref: "circular" };
    if (depth > 6) return { $truncated: true };
    seen.add(v);
    if (Array.isArray(v)) return v.slice(0, 500).map((x) => encode(x, depth + 1, seen));
    if (v instanceof Map) return Object.fromEntries([...v].slice(0, 500).map(([k, x]) => [String(k), encode(x, depth + 1, seen)]));
    if (v instanceof Set) return [...v].slice(0, 500).map((x) => encode(x, depth + 1, seen));
    const out = {};
    for (const k of Object.keys(v).slice(0, 500)) {
      try {
        out[k] = encode(v[k], depth + 1, seen);
      } catch {
        out[k] = "[unreadable]";
      }
    }
    return out;
  }

  // "at fn (url:line:col)" (Chrome) or "fn@url:line:col" (Firefox, Safari)
  function frames(stack) {
    const out = [];
    for (const line of String(stack || "").split("\n")) {
      const m = line.match(/at (?:(.+?) \()?(.+?):(\d+):(\d+)\)?$/) || line.match(/^(.*?)@(.+?):(\d+):(\d+)$/);
      if (!m) continue;
      const file = m[2];
      out.push({ fn: m[1] || undefined, file, line: +m[3], col: +m[4], vendor: /node_modules|\/@vite\/|\/\.vite\/|webpack-internal|chrome-extension:|\/browser\.js/.test(file) || undefined });
    }
    return out;
  }

  // Functions that only pass a call on (a fetch wrapper, a logging helper) are skipped when they
  // are named in data-origin-skip="ledgered,withRetry" (or window.GLINT_ORIGIN_SKIP, or
  // GLINT_ORIGIN_SKIP for an Electron app), and so are library frames above the page's own code.
  const skip = String((me && me.dataset.originSkip) || window.GLINT_ORIGIN_SKIP || (electron && electron.originSkip) || "")
    .split(",")
    .map((x) => x.trim())
    .filter(Boolean);
  const skipped = (f) => !!f.fn && (skip.includes(f.fn) || skip.includes(f.fn.split(".").pop()));

  // The caller of glint(), a request or a log: the first frame outside this file, past skipped
  // ones; `stack` keeps the next few callers for requests and logs.
  function site(withStack) {
    const all = frames(new Error().stack).filter((x) => !/\/v1\/browser\.js/.test(x.file));
    let i = 0;
    while (i < all.length - 1 && (skipped(all[i]) || (all[i].vendor && all.slice(i + 1).some((x) => !x.vendor)))) i++;
    const f = all[i];
    if (!f) return {};
    const o = { file: f.file, line: f.line, col: f.col, fn: f.fn };
    const rest = all.slice(i + 1, i + 6).map((x) => ({ file: x.file, line: x.line, fn: x.fn }));
    if (withStack && rest.length) o.stack = rest;
    return o;
  }

  const newId = () => (crypto.randomUUID ? crypto.randomUUID() : "b-" + Date.now().toString(36) + Math.random().toString(36).slice(2));
  const scopes = []; // measures being run: what is sent inside nests under them

  function send(kind, payload, meta, origin, fixedId) {
    const id = fixedId || newId();
    try {
      const e = { id, ts: new Date().toISOString(), run, kind, payload, origin: { lang: "js", runtime: "browser", sdk: SDK, host: location.host, ...origin } };
      const parent = scopes[scopes.length - 1];
      if (parent && parent !== id) e.parent = parent;
      if (project) e.project = project;
      if (meta && Object.keys(meta).length) e.meta = meta;
      queue.push(e);
      if (queue.length > 500) queue.shift();
      if (!timer) timer = setTimeout(flush, 60);
    } catch {
      // never break the page
    }
    return id;
  }

  /** What glint() returns: changes how the events just sent are shown. */
  function entry(ids) {
    const update = (change) => {
      ids.forEach((target) => send("core.update", { target, ...change }, {}, {}));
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

  function flush() {
    timer = null;
    if (!queue.length) return;
    if (bridge) {
      try {
        bridge.send(JSON.stringify(queue.splice(0)));
      } catch {
        // the window is closing: drop
      }
      return;
    }
    if (!realFetch) return;
    const body = JSON.stringify(queue.splice(0));
    sending = true;
    try {
      realFetch(base + "/v1/events", { method: "POST", headers: { "content-type": "application/json" }, body, keepalive: body.length < 60000 })
        .then((res) => {
          // glintd takes events only from dev origins it knows: say once how to add this one.
          if (res.status === 403 && !refused) {
            refused = true;
            realWarn(`Glint: glintd refused events from ${location.origin}. Add it to browser_origins in Glint's Settings or ~/.glint/config.toml, e.g. browser_origins = ["${location.hostname.split(".").length > 2 ? location.hostname.replace(/^[^.]+\./, "*.") : location.hostname}"].`);
          }
        })
        .catch(() => {});
    } catch {
      // glintd is down: drop
    } finally {
      sending = false;
    }
  }
  addEventListener("pagehide", flush);

  function exception(err, label) {
    const e = err instanceof Error ? err : new Error(typeof err === "string" ? err : JSON.stringify(encode(err)));
    const fr = frames(e.stack);
    const top = fr.find((f) => !f.vendor) || fr[0] || {};
    return send("core.exception", { class: e.name || "Error", message: e.message, frames: fr }, label ? { label } : {}, { file: top.file, line: top.line, fn: top.fn });
  }

  // ---- what the page does, without code
  addEventListener(
    "error",
    (ev) => {
      if (ev.target && ev.target !== window && (ev.target.src || ev.target.href)) {
        send("core.log", { message: `failed to load ${ev.target.tagName.toLowerCase()} ${ev.target.src || ev.target.href}` }, { level: "warn" }, site());
      } else if (ev.error) {
        exception(ev.error, "uncaught");
      } else if (ev.message) {
        send("core.exception", { class: "Error", message: ev.message, frames: ev.filename ? [{ file: ev.filename, line: ev.lineno, col: ev.colno }] : [] }, { label: "uncaught" }, { file: ev.filename, line: ev.lineno });
      }
    },
    true,
  );
  addEventListener("unhandledrejection", (ev) => exception(ev.reason, "unhandled rejection"));

  // Console-style formatting: "%s and %o" filled from the arguments, as the console shows it.
  function short(a) {
    if (typeof a === "string") return a;
    if (a instanceof Error) return `${a.name}: ${a.message}`;
    if (a && typeof a === "object" && typeof a.name === "string") return a.name; // e.g. a block type
    try {
      const s = JSON.stringify(encode(a));
      return s && s.length > 300 ? s.slice(0, 300) + "…" : String(s);
    } catch {
      return String(a);
    }
  }
  function format(args) {
    if (typeof args[0] !== "string" || !/%[sdifoOc]/.test(args[0])) return args.map(short).join(" ");
    let i = 1;
    const head = args[0].replace(/%[sdifoOc]/g, (m) => (m === "%c" ? (i++, "") : i < args.length ? short(args[i++]) : m));
    return [head, ...args.slice(i).map(short)].join(" ");
  }

  const quietConsole = { log: "info", info: "info", debug: "debug" };
  for (const method of ["error", "warn", ...(quietWrapped ? Object.keys(quietConsole) : [])]) {
    const orig = console[method];
    const level = quietConsole[method] || method;
    console[method] = function (...args) {
      try {
        if (quietConsole[method] && (!captureAll || !roomForQuiet())) return orig.apply(this, args);
        const msg = format(args);
        send("core.log", { message: msg.slice(0, 4000) }, { level, label: `console.${method}` }, site(true));
      } catch {
        // ignore
      }
      return orig.apply(this, args);
    };
  }

  // `at` is taken when the request starts: once it settles, the caller is gone from the stack.
  function request(at, method, url, status, ms, error) {
    const level = error || status >= 500 ? "error" : status >= 400 ? "warn" : "info";
    if (level === "info" && !roomForQuiet()) return;
    const what = error ? `failed: ${error}` : `→ ${status}`;
    send("core.log", { message: `${method} ${url} ${what}`, fields: { method, url, status: status || null, duration_ms: Math.round(ms) } }, { level, label: "request" }, at);
  }

  if (realFetch) {
    window.fetch = function (input, init) {
      if (sending) return realFetch(input, init);
      const method = ((init && init.method) || (input && input.method) || "GET").toUpperCase();
      const url = typeof input === "string" ? input : (input && input.url) || String(input);
      const t = performance.now();
      const at = site(true);
      try {
        if (traced(url)) {
          const headers = new Headers((init && init.headers) || (input && typeof input === "object" && input.headers) || undefined);
          if (!headers.has("traceparent")) {
            headers.set("traceparent", traceparent());
            init = { ...(init || {}), headers };
          }
        }
      } catch {
        // leave the call as it was
      }
      return realFetch(input, init).then(
        (res) => {
          if (res.status >= 400 || captureAll) request(at, method, url, res.status, performance.now() - t);
          return res;
        },
        (err) => {
          request(at, method, url, 0, performance.now() - t, (err && err.message) || "network error");
          throw err;
        },
      );
    };
  }
  if (window.XMLHttpRequest) {
    const open = XMLHttpRequest.prototype.open;
    const sendX = XMLHttpRequest.prototype.send;
    const setHeader = XMLHttpRequest.prototype.setRequestHeader;
    XMLHttpRequest.prototype.open = function (method, url, ...rest) {
      this.__glint = { method: String(method).toUpperCase(), url: String(url) };
      return open.call(this, method, url, ...rest);
    };
    // The page's own traceparent wins.
    XMLHttpRequest.prototype.setRequestHeader = function (name, value) {
      if (this.__glint && String(name).toLowerCase() === "traceparent") this.__glint.traced = true;
      return setHeader.call(this, name, value);
    };
    XMLHttpRequest.prototype.send = function (...args) {
      const info = this.__glint;
      if (info) {
        try {
          if (traced(info.url) && !info.traced) this.setRequestHeader("traceparent", traceparent());
        } catch {
          // already sent, or a header the call does not allow
        }
        const t = performance.now();
        const at = site(true);
        this.addEventListener("loadend", () => {
          if (this.status === 0) request(at, info.method, info.url, 0, performance.now() - t, "network error");
          else if (this.status >= 400 || captureAll) request(at, info.method, info.url, this.status, performance.now() - t);
        });
      }
      return sendX.apply(this, args);
    };
  }

  // ---- markers
  function glint(...values) {
    const at = site();
    return entry(values.map((v) => (v instanceof Error ? exception(v) : send("core.value", { value: encode(v) }, {}, at))));
  }
  glint.log = (message, fields, level = "info") => entry([send("core.log", fields === undefined ? { message: String(message) } : { message: String(message), fields: encode(fields) }, { level }, site())]);
  glint.exception = (err) => entry([exception(err)]);
  glint.table = (rows, columns) => entry([send("core.table", columns ? { rows: encode(Array.from(rows || [])), columns: Array.from(columns, String) } : { rows: encode(Array.from(rows || [])) }, {}, site())]);
  glint.send = (kind, payload, meta) => entry([send(String(kind), encode(payload), meta ? encode(meta) : {}, site())]);
  /** Times fn (sync or async); what it sends meanwhile nests under the measure. */
  glint.measure = (name, fn) => {
    const id = newId(), at = site(), t = performance.now();
    const done = () => send("core.measure", { name: String(name), duration_ms: Math.round((performance.now() - t) * 1000) / 1000 }, {}, at, id);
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
  /** Stops here (await it) until someone presses Continue in Glint, then gives back the value they
      gave, or undefined. A Stop rejects with an error named GlintStop. */
  glint.pause = async (reason) => {
    if (!realFetch) return undefined;
    const id = (crypto.randomUUID && crypto.randomUUID()) || "p-" + Date.now().toString(36) + Math.random().toString(36).slice(2);
    queue.push({ id, ts: new Date().toISOString(), run, kind: "ctl.pause", payload: reason === undefined ? {} : { reason: String(reason) }, ...(project ? { project } : {}), origin: { lang: "js", runtime: "browser", sdk: SDK, host: location.host, ...site() } });
    clearTimeout(timer);
    timer = null;
    const body = JSON.stringify(queue.splice(0));
    try {
      await realFetch(base + "/v1/events", { method: "POST", headers: { "content-type": "application/json" }, body });
    } catch {
      return undefined;
    }
    const deadline = Date.now() + 300000;
    while (Date.now() < deadline) {
      let res;
      try {
        res = await realFetch(`${base}/v1/ctl/${encodeURIComponent(id)}?timeout_s=25`);
      } catch {
        return undefined;
      }
      if (res.status === 204) continue;
      if (res.status !== 200) return undefined;
      const answer = await res.json();
      if (answer.action === "stop") {
        const e = new Error("stopped from Glint");
        e.name = "GlintStop";
        throw e;
      }
      return answer.value;
    }
    return undefined;
  };
  window.__glint = { run, project, trace, flush, format };
  if (typeof window.glint === "undefined") window.glint = glint;
  send("core.log", { message: `${location.pathname}${location.search}`, fields: { url: location.href, title: document.title } }, { label: (electron && electron.label) || "page", trace }, {});
})();
