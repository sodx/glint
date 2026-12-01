// Framework integrations for Node, with no code: the global shim (sdks/global/global.mjs) calls
// install() and every HTTP server in the process reports on its own.
//
// - Each request an http/https server handles (Express, Next.js, Fastify, Koa, plain node:http)
//   is a run with one root event, a core.measure named like "GET /orders/:id → 500", with method,
//   route, status, time, memory and number of queries; what the request sends nests under it.
//   Other servers than Express and Next.js (a dev server serving assets, a proxy) report only the
//   requests that sent something or failed with a 5xx.
// - Express: each request is a call tree of its phases (middleware, the route, render, the
//   response), each the parent of what ran in it; errors that reach error handling, with the
//   request they happened in (an error middleware is placed before the app's first error handler
//   at its first request).
// - Whose code (docs/design/request-trace.md): queries, exceptions, logs and failed fetches name
//   the component behind them (`app`, `package name`; none for the framework), and the request's
//   root counts queries, query time and problems per component.
// - Errors a framework only prints (Next.js logs route errors with console.error) are reported
//   as exceptions when they are printed while a request runs.
// - Failed fetch() calls: network errors, 4xx and 5xx (connection refused on this machine, a server
//   not up yet, only as a warning).
// - SQL of pg, mysql2, node:sqlite, better-sqlite3 and Prisma, with the app line that ran it.
// - Errors the app catches and logs: console.error outside a request, pino, winston and
//   electron-log at error level, marked handled.
//
// GLINT_FRAMEWORKS=off turns all of it off. Off when the SDK is (NODE_ENV=production).

import { internal } from "./index.js";

const { config, ulid, emit, current, withContext, parseStack, exceptionPayload, encode, SDK_PATH } = internal;
const reported = new WeakSet();
const SKIP = /^\/(_next\/|__nextjs|__webpack_hmr|@vite\/|@fs\/|@id\/|node_modules\/|favicon\.ico)/;
let installed = false;

const now = () => performance.now();
const isOff = () => !config.enabled || /^(0|off|false|no)$/i.test(process.env.GLINT_FRAMEWORKS || "");

/** The first frame of the app's own code: outside node_modules, Node itself and Glint, past
    wrappers that only forward their call (index.js pickFrame), with its callers in `stack`. */
const appSite = internal.appSite;

// ---------------------------------------------------------------- whose code

// Packages that are the framework itself: an event from them has no component and counts as the
// framework in the request's summary.
const FRAMEWORK = new Set(["express", "router", "body-parser", "finalhandler", "serve-static", "send", "raw-body", "next", "react", "react-dom", "scheduler", "fastify", "avvio", "find-my-way", "koa", "koa-compose"]);
// Packages that run what other code asks for (database drivers and ORMs, loggers): the query or
// log belongs to the code that called them.
const RUNS_FOR_CALLER = /^(pg|pg-pool|pg-protocol|pg-cursor|mysql|mysql2|better-sqlite3|sqlite3|sqlite|prisma|knex|sequelize|typeorm|drizzle-orm|kysely|mongoose|mongodb|objection|postgres|ioredis|redis|tedious|mssql|oracledb|pino|winston|logform|readable-stream|electron-log|sonic-boom|thread-stream|@prisma\/.+|@mikro-orm\/.+|@neondatabase\/.+|@libsql\/.+|@planetscale\/.+|@redis\/.+|@next\/.+|react-server-dom-.+)$/;

/** The package a file belongs to ("pg", "@scope/name"), or null for the project's own code. */
function packageOf(file) {
  const f = file.replace(/\\/g, "/");
  const i = f.lastIndexOf("/node_modules/");
  if (i >= 0) {
    const [a, b] = f.slice(i + 14).split("/");
    return a.startsWith("@") && b ? `${a}/${b}` : a;
  }
  // Next.js with webpack bundles server packages into .next/server/vendor-chunks/<name>.js
  const v = f.match(/\/\.next\/server\/vendor-chunks\/([^/]+)\.js$/);
  return v ? v[1] : null;
}

/** Whose code a stack is (frames innermost first): the first frame that is not Node, Glint, the
    framework or a package that runs for its caller. "app", "package name", or null. */
function componentOf(frames) {
  try {
    for (const x of frames || []) {
      const file = x && x.file;
      if (!file || file.startsWith("node:") || file.startsWith("internal/") || file.startsWith(internal.SDK_PATH)) continue;
      if (file.includes("/sdks/global/") || file.endsWith("global.mjs") || !/[\\/]/.test(file)) continue;
      const pkg = packageOf(file);
      if (pkg === null) return "app";
      if (FRAMEWORK.has(pkg) || RUNS_FOR_CALLER.test(pkg)) continue;
      return `package ${pkg}`;
    }
  } catch {
    // no component
  }
  return null;
}

/** appSite() and the component, from one stack walk (SQL, fetch: events sent anyway). */
function where() {
  const stack = new Error().stack;
  const site = appSite(stack);
  const component = componentOf(parseStack(stack));
  if (component) site.component = component;
  return site;
}

/** Splits a where() result into the event's site and its component. */
function placed(at) {
  const { component, ...site } = at || {};
  return [site, component || null];
}

/** Counts into the request's per-component summary (queries, their time, problems). */
function tally(component, queries, ms, problems) {
  const stats = current().stats;
  if (!stats) return;
  const by = stats.components || (stats.components = new Map());
  const row = by.get(component) || { queries: 0, ms: 0, problems: 0 };
  row.queries += queries;
  row.ms += ms;
  row.problems += problems;
  by.set(component, row);
}

/** The root's `components`: up to 8, busiest first; the framework's own row under its name. */
function componentsSummary(stats, label) {
  if (!stats.components || !stats.components.size) return undefined;
  const rows = [...stats.components].map(([name, r]) => ({ name: name || label, queries: r.queries, ms: r.ms, problems: r.problems }));
  rows.sort((a, b) => b.queries - a.queries || b.problems - a.problems);
  return rows.slice(0, 8).map((r) => {
    const out = { name: r.name, queries: r.queries };
    if (r.ms > 0) out.query_ms = Math.round(r.ms * 100) / 100;
    if (r.problems) out.problems = r.problems;
    return out;
  });
}

// ---------------------------------------------------------------- request trace

// A request's phases (docs/design/request-trace.md): a mark opens a phase with its id chosen up
// front, and what runs inside it names that id as its parent (the AsyncLocalStorage context).
// A mark costs a ulid and a clock read, no stack walk. The phase measures are sent with the root,
// when the request ends; each lasts until the next mark or the end.
const MAX_PHASES = 64;

function startPhase(trace, name, kind) {
  if (!trace || trace.responded || trace.phases.length >= MAX_PHASES) return null;
  const phase = { name, kind, at: now(), id: ulid(), events: 0 };
  trace.phases.push(phase);
  if (kind === "response") trace.responded = true;
  return phase;
}

function inPhase(phase, fn, self, args) {
  return withContext({ ...current(), parent: phase.id, phase }, () => fn.apply(self, args));
}

/** The phases to send: a middleware that took under a millisecond and sent nothing folds into
    one "middleware" phase with its neighbours of the same kind. */
function phaseList(trace, end) {
  const out = [];
  trace.phases.forEach((p, i) => {
    const until = i + 1 < trace.phases.length ? trace.phases[i + 1].at : end;
    const last = out[out.length - 1];
    if (p.kind === "middleware" && until - p.at < 1 && !p.events) {
      if (last && last.fold) last.until = until;
      else out.push({ name: "middleware", id: p.id, at: p.at, until, fold: true });
    } else {
      out.push({ name: p.name, id: p.id, at: p.at, until });
    }
  });
  return out;
}

function emitPhases(ctx, root, end) {
  for (const p of phaseList(ctx.trace, end)) {
    withContext({ run: ctx.run, parent: root }, () => emit("core.measure", { name: p.name, duration_ms: Math.round((p.until - p.at) * 100) / 100 }, undefined, p.id, {}));
  }
}

function framework() {
  if (process.env.NEXT_RUNTIME || process.env.__NEXT_PRIVATE_ORIGIN || process.argv.some((a) => /[\\/]next[\\/]/.test(a))) return "Next.js";
  return null;
}

// ---------------------------------------------------------------- requests

// What replay needs of a request (POST /v1/replay): its headers and the first BODY_MAX bytes of
// its body. glintd redacts secrets in both before storing them.
const BODY_MAX = 65536;
const GLINT_ID = /^[A-Za-z0-9._:~-]{1,100}$/;
const TRACEPARENT = /^[0-9a-f]{2}-([0-9a-f]{32})-[0-9a-f]{16}-[0-9a-f]{2}$/;

/** `00-<trace id>-<span id>-01` (W3C traceparent) → the trace id: a page with Glint's browser
    script sends one with its own calls, which links this request's run to that page. */
export function traceOf(header) {
  const m = typeof header === "string" ? TRACEPARENT.exec(header.trim().toLowerCase()) : null;
  return m && m[1] !== "0".repeat(32) ? m[1] : null;
}

function keepRequest(req) {
  const kept = { headers: {}, chunks: [], size: 0, bytes: 0, run: null, replayOf: null };
  try {
    const raw = req.rawHeaders || [];
    for (let i = 0; i + 1 < raw.length; i += 2) {
      const name = String(raw[i]);
      const low = name.toLowerCase();
      const value = String(raw[i + 1]);
      if (low === "x-glint-run") kept.run = GLINT_ID.test(value) ? value : null;
      else if (low === "x-glint-replay-of") kept.replayOf = GLINT_ID.test(value) ? value : null;
      else if (!low.startsWith("x-glint-")) kept.headers[name] = name in kept.headers ? `${kept.headers[name]}, ${value}` : value;
    }
    // The HTTP parser pushes body chunks into the request: a copy is taken there, whether or
    // not (and however) the app reads them, without changing the stream's flow.
    const push = req.push;
    if (typeof push === "function") {
      req.push = function (chunk, encoding) {
        try {
          if (chunk != null) {
            const b = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk, encoding);
            kept.bytes += b.length;
            if (kept.size < BODY_MAX) {
              const part = b.subarray(0, BODY_MAX - kept.size);
              kept.chunks.push(part);
              kept.size += part.length;
            }
          }
        } catch {
          // never break the request
        }
        return push.apply(this, arguments);
      };
    }
  } catch {
    // never break the request
  }
  return kept;
}

function requestPayload(kept) {
  const out = { headers: kept.headers };
  if (kept.size) {
    const body = Buffer.concat(kept.chunks);
    const text = body.toString("utf8");
    if (Buffer.from(text, "utf8").equals(body)) out.body = text;
    else {
      out.body = body.toString("base64");
      out.body_encoding = "base64";
    }
    if (kept.bytes > kept.size) {
      out.body_truncated = true;
      out.body_bytes = kept.bytes;
    }
  }
  return out;
}

function wrapRequest(server, req, res, handle) {
  const path = String(req.url || "/").split("?")[0];
  if (isOff() || current().req || SKIP.test(path)) return handle();
  const root = ulid();
  const kept = keepRequest(req);
  // stats is shared by reference: contexts derived from this one (pools) count into it.
  const ctx = { run: kept.run || `js-${root}`, parent: root, req, stats: { queries: 0, sqlMs: 0, events: 0, label: framework() }, t0: now() };
  const listener = server.listeners("request")[0];
  if (listener && typeof listener.handle === "function" && typeof listener.use === "function" && typeof listener.set === "function") {
    ctx.stats.label = "Express";
    patchExpress(listener);
    ctx.trace = { phases: [], responded: false };
    // The response phase starts when the headers go out (res.end writes them through writeHead
    // too). Wrapped on this response only, the way on-headers does it; nothing compares it.
    const writeHead = res.writeHead;
    if (typeof writeHead === "function") {
      res.writeHead = function () {
        try {
          if (ctx.trace.phases.length) startPhase(ctx.trace, "response", "response");
          ctx.trace.responded = true;
        } catch {
          // never break the response
        }
        return writeHead.apply(this, arguments);
      };
    }
  }
  let done = false;
  const finish = () => {
    if (done) return;
    done = true;
    try {
      const status = res.headersSent || res.writableFinished ? res.statusCode : null;
      let route = null;
      if (req.route && typeof req.route.path === "string") route = (req.baseUrl || "") + req.route.path;
      // A plain node:http server (a dev server serving assets, a proxy) reports only requests
      // that sent something or failed; Express and Next.js report every request.
      if (!ctx.stats.label && !ctx.stats.events && !(status >= 500)) return;
      const label = ctx.stats.label || "Node HTTP";
      const end = now();
      const name = `${req.method} ${route || path}${status ? ` → ${status}` : ""}${res.writableFinished ? "" : " (closed early)"}`;
      const payload = {
        name,
        duration_ms: Math.round((end - ctx.t0) * 10) / 10,
        memory_bytes: process.memoryUsage().rss,
        method: req.method,
        url: `${req.socket && req.socket.encrypted ? "https" : "http"}://${req.headers.host || ""}${req.url}`,
        route: route || undefined,
        status: status || undefined,
        queries: ctx.stats.queries,
        sql_ms: Math.round(ctx.stats.sqlMs * 100) / 100,
        components: componentsSummary(ctx.stats, label),
        request: requestPayload(kept),
        replay_of: kept.replayOf || undefined,
      };
      const meta = { label };
      const trace = traceOf(Object.entries(kept.headers).find(([k]) => k.toLowerCase() === "traceparent")?.[1]);
      if (trace) meta.trace = trace;
      if (status >= 500) meta.level = "error";
      if (ctx.trace) emitPhases(ctx, root, end);
      withContext({ run: ctx.run }, () => emit("core.measure", payload, meta, root, {}));
    } catch {
      // never break the server
    }
  };
  res.once("finish", finish);
  res.once("close", finish);
  return withContext(ctx, handle);
}

function patchServers(mod) {
  const proto = mod.Server && mod.Server.prototype;
  if (!proto || proto.__glint) return;
  proto.__glint = true;
  const original = proto.emit;
  proto.emit = function (event, req, res) {
    if (event !== "request" || !res) return original.apply(this, arguments);
    const args = arguments;
    return wrapRequest(this, req, res, () => original.apply(this, args));
  };
}

// ---------------------------------------------------------------- exceptions

function reportError(err, extra) {
  if (isOff() || !err || typeof err !== "object" || reported.has(err)) return;
  reported.add(err);
  try {
    const p = exceptionPayload(err);
    const ctx = current();
    const context = { ...extra };
    if (ctx.req) {
      context.method = ctx.req.method;
      context.url = ctx.req.url;
      if (ctx.req.route && ctx.req.route.path) context.route = (ctx.req.baseUrl || "") + ctx.req.route.path;
    }
    const component = componentOf(p.frames);
    if (component) context.component = component;
    tally(component, 0, 0, 1);
    if (Object.keys(context).length) p.context = encode(context);
    const f = (p.frames || []).find((x) => x.file && !x.vendor && !x.file.startsWith("node:"));
    emit("core.exception", p, { level: "error", label: (ctx.stats && ctx.stats.label) || "Node" }, undefined, f ? { file: f.file, line: f.line, col: f.col, fn: f.fn } : {});
  } catch {
    // never break the app
  }
}

const expressApps = new WeakSet();
function patchExpress(app) {
  if (expressApps.has(app)) return;
  expressApps.add(app);
  try {
    const router = app._router || app.router;
    if (!router || !Array.isArray(router.stack)) return;
    // eslint-disable-next-line no-unused-vars
    app.use(function glintErrors(err, req, res, next) {
      reportError(err);
      next(err);
    });
    const stack = router.stack;
    const layer = stack.pop();
    const i = stack.findIndex((l) => l && typeof l.handle === "function" && l.handle.length === 4);
    stack.splice(i < 0 ? stack.length : i, 0, layer);
    patchLayer(Object.getPrototypeOf(layer));
    patchRender(app.response);
  } catch {
    // an Express we do not know: requests are still reported
  }
}

// Express phases. What is wrapped is Layer.prototype's dispatch methods (handle_request and
// handle_error in Express 4, handleRequest and handleError in router 2 / Express 5) and the
// app's res.render: every layer keeps the `handle` the app gave it, so app.use(), router.stack
// and anything that looks a middleware up by identity see exactly what the app registered, and
// neither Express nor router compares these methods' identity anywhere.
const patchedLayers = new WeakSet();
const routeInner = new WeakSet(); // the handlers inside a route: part of the route's phase

function patchLayer(proto) {
  if (!proto || patchedLayers.has(proto)) return;
  patchedLayers.add(proto);
  for (const [method, errors] of [["handle_request", false], ["handleRequest", false], ["handle_error", true], ["handleError", true]]) {
    const original = proto[method];
    if (typeof original !== "function") continue;
    proto[method] = function () {
      let phase = null;
      try {
        phase = layerPhase(this, errors);
      } catch {
        phase = null;
      }
      return phase ? inPhase(phase, original, this, arguments) : original.apply(this, arguments);
    };
  }
}

/** The phase a layer opens, or null: a middleware by its function name, a route by its path,
    an error handler; routers and mounted apps open none (their own layers do). */
function layerPhase(layer, errors) {
  const ctx = current();
  const trace = ctx.trace;
  if (!trace || trace.responded || isOff()) return null;
  const fn = layer.handle;
  if (typeof fn !== "function" || routeInner.has(layer)) return null;
  // Express calls every layer on both paths; each runs only on its own.
  if (errors !== (fn.length === 4) || fn.name === "glintErrors") return null;
  if (layer.route) {
    for (const l of layer.route.stack || []) routeInner.add(l);
    const req = ctx.req || {};
    return startPhase(trace, `route ${req.method} ${req.baseUrl || ""}${String(layer.route.path)}`, "route");
  }
  if (Array.isArray(fn.stack) || fn.name === "mounted_app") return null;
  if (errors) return startPhase(trace, `error handler ${fn.name || "(anonymous)"}`, "error");
  return startPhase(trace, `middleware ${fn.name || "(anonymous)"}`, "middleware");
}

/** res.render: a render phase for the view, the parent of what the template engine does. */
function patchRender(proto) {
  const original = proto && proto.render;
  if (typeof original !== "function" || original.__glint) return;
  const render = function (view) {
    let phase = null;
    try {
      if (!isOff()) phase = startPhase(current().trace, `render ${view}`, "render");
    } catch {
      phase = null;
    }
    return phase ? inPhase(phase, original, this, arguments) : original.apply(this, arguments);
  };
  render.__glint = true;
  proto.render = render;
}

function patchConsole() {
  const original = console.error;
  console.error = function (...args) {
    try {
      if (current().req) {
        for (const a of args) if (a instanceof Error) reportError(a);
      } else {
        reportHandled("console.error", args, new Error().stack);
      }
    } catch {
      // ignore
    }
    return original.apply(this, args);
  };
  // GLINT_LOG_PATTERN: an app that reports its failures with console.log or console.warn
  // ("[selftest] FAIL …"): lines matching this regex count as handled errors too.
  let pattern = null;
  try {
    if (process.env.GLINT_LOG_PATTERN) pattern = new RegExp(process.env.GLINT_LOG_PATTERN);
  } catch {
    pattern = null; // not a valid regex: nothing changes
  }
  if (!pattern) return;
  for (const name of ["log", "warn", "info"]) {
    const orig = console[name];
    if (typeof orig !== "function") continue;
    console[name] = function (...args) {
      try {
        const text = args.map((a) => (typeof a === "string" ? a : a instanceof Error ? a.message : safeJson(a))).join(" ");
        if (!current().req && pattern.test(text)) reportHandled(`console.${name}`, args, new Error().stack);
      } catch {
        // ignore
      }
      return orig.apply(this, args);
    };
  }
}

// ---------------------------------------------------------------- handled errors

// An app that catches its errors and logs them never crashes, so nothing reaches Glint: errors
// written with console.error (outside a request), pino's error and fatal, winston's error and
// electron-log's error are reported too, marked `handled` (caught, not a crash). Only calls from
// the app's own code count: a library's own console.error stays the library's. At most 30 a
// second, so a loop that logs on every turn cannot flood Glint.
let budget = { at: 0, left: 30 };
function reportHandled(label, args, stack) {
  if (isOff() || /^(0|off|false|no)$/i.test(process.env.GLINT_HANDLED || "")) return;
  const caller = parseStack(stack).find((x) => x.file && !x.file.startsWith(SDK_PATH) && !x.file.includes("/sdks/global/") && !x.file.endsWith("global.mjs") && !/[\\/]node_modules[\\/](pino|winston|electron-log|logform|readable-stream)[\\/]/.test(x.file));
  if (!caller || caller.vendor || caller.file.startsWith("node:")) return;
  const now = Date.now();
  if (now - budget.at > 1000) budget = { at: now, left: 30 };
  if (budget.left-- <= 0) return;
  const site = { file: caller.file, line: caller.line, col: caller.col, fn: caller.fn };
  const list = Array.isArray(args) ? args : [args];
  const err = list.find((a) => a instanceof Error) || list.map((a) => a && typeof a === "object" && a.err instanceof Error ? a.err : null).find(Boolean);
  const text = list
    .filter((a) => a !== err && !(a && typeof a === "object" && a.err === err))
    .map((a) => (typeof a === "string" ? a : a instanceof Error ? a.message : safeJson(a)))
    .join(" ")
    .trim()
    .slice(0, 2000);
  try {
    if (err) {
      if (reported.has(err)) return;
      reported.add(err);
      const p = exceptionPayload(err);
      const component = componentOf(p.frames);
      tally(component, 0, 0, 1);
      if (text || component) p.context = encode({ log: text || undefined, component: component || undefined });
      const f = (p.frames || []).find((x) => x.file && !x.vendor && !x.file.startsWith("node:"));
      emit("core.exception", p, { level: "error", label, handled: true }, undefined, f ? { file: f.file, line: f.line, col: f.col, fn: f.fn } : site);
    } else if (text) {
      const component = componentOf(parseStack(stack));
      tally(component, 0, 0, 1);
      const p = { message: text };
      if (component) p.fields = { component };
      emit("core.log", p, { level: "error", label, handled: true }, undefined, site);
    }
  } catch {
    // never break the app
  }
}

function safeJson(v) {
  try {
    return JSON.stringify(v);
  } catch {
    return String(v);
  }
}

/** pino: every level method writes through one prototype method that gets the level number. */
function patchPino(pino, requireFrom) {
  const writeSym = pino && pino.symbols && pino.symbols.writeSym;
  // pino 9 and older export the prototype; pino 10 a function that derives one from it
  const exported = writeSym && requireFrom("./lib/proto.js");
  const proto = typeof exported === "function" ? Object.getPrototypeOf(exported()) : exported;
  if (!proto || typeof proto[writeSym] !== "function" || proto.__glint) return;
  proto.__glint = true;
  const write = proto[writeSym];
  proto[writeSym] = function (obj, msg, num) {
    if (typeof num === "number" && num >= 50) {
      try {
        reportHandled("pino", [obj, msg].filter((x) => x !== undefined && x !== null && x !== ""), new Error().stack);
      } catch {
        // ignore
      }
    }
    return write.apply(this, arguments);
  };
}

/** winston: every log call goes through Logger.write(info). */
function patchWinston(requireFrom) {
  const Logger = requireFrom("./winston/logger.js");
  const proto = Logger && Logger.prototype;
  if (!proto || proto.__glint) return;
  proto.__glint = true;
  const write = proto.write;
  const LEVEL = Symbol.for("level");
  proto.write = function (info, ...rest) {
    try {
      const level = info && (info[LEVEL] || info.level);
      if (level === "error" || level === "crit" || level === "alert" || level === "emerg") {
        const err = info instanceof Error ? info : info.stack && info.message ? Object.assign(new Error(info.message), { stack: info.stack }) : null;
        reportHandled("winston", err ? [err] : [info.message], new Error().stack);
      }
    } catch {
      // ignore
    }
    return write.call(this, info, ...rest);
  };
}

/** electron-log: its hooks see every message before the transports. */
function patchElectronLog(log) {
  const target = log && (log.default || log);
  if (!target || !Array.isArray(target.hooks) || target.__glint) return;
  target.__glint = true;
  const seen = new WeakSet();
  target.hooks.push((message) => {
    try {
      if (message && message.level === "error" && !seen.has(message)) {
        seen.add(message);
        reportHandled("electron-log", message.data || [], new Error().stack);
      }
    } catch {
      // ignore
    }
    return message;
  });
}

// ---------------------------------------------------------------- fetch

function refusedLocally(url, error) {
  const code = (error && error.cause && error.cause.code) || (error && error.code) || "";
  const refused = code === "ECONNREFUSED" || /ECONNREFUSED/.test(String(error && error.cause && error.cause.message));
  if (!refused) return false;
  try {
    const h = new URL(url).hostname.replace(/^\[|\]$/g, "");
    return h === "localhost" || h === "::1" || h.startsWith("127.") || h.endsWith(".localhost");
  } catch {
    return false;
  }
}

function patchFetch() {
  const original = globalThis.fetch;
  if (typeof original !== "function" || original.__glint) return;
  const patched = function fetch(input, init) {
    const url = typeof input === "string" ? input : input instanceof URL ? input.href : (input && input.url) || String(input);
    if (isOff() || url.startsWith(config.url.replace(/\/$/, ""))) return original.apply(this, arguments);
    const method = String((init && init.method) || (input && input.method) || "GET").toUpperCase();
    const [site, component] = placed(where());
    const t0 = now();
    const failed = (status, error) => {
      const p = { method, url, duration_ms: Math.round((now() - t0) * 10) / 10 };
      if (component) p.component = component;
      if (status) p.status = status;
      if (error) p.error = `${error.name || "Error"}: ${error.message}${error.cause && error.cause.message ? ` (${error.cause.message})` : ""}`;
      // Nothing listening on this machine yet (a check polling a server that is still booting) is
      // not a program failure: recorded as a warning, so problems, hooks and the status line skip it.
      const refused = error && refusedLocally(url, error);
      if (refused) p.refused = true;
      else tally(component, 0, 0, 1);
      emit("http.request", p, { level: (error && !refused) || status >= 500 ? "error" : "warn", label: "fetch" }, undefined, site);
    };
    return original.apply(this, arguments).then(
      (res) => {
        if (res.status >= 400) failed(res.status);
        return res;
      },
      (err) => {
        if (!(err && err.name === "AbortError")) failed(null, err);
        throw err;
      },
    );
  };
  patched.__glint = true;
  globalThis.fetch = patched;
}

// ---------------------------------------------------------------- SQL

/** One sql.query; `at` is a where() result (the app line and the component). */
function sql(text, bindings, conn, ms, rows, error, at) {
  const ctx = current();
  if (ctx.stats) {
    ctx.stats.queries++;
    ctx.stats.sqlMs += ms;
  }
  const [site, component] = placed(at);
  tally(component, 1, ms, error ? 1 : 0);
  const p = { sql: String(text), duration_ms: Math.round(ms * 1000) / 1000, conn };
  if (component) p.component = component;
  if (bindings && (!Array.isArray(bindings) || bindings.length)) p.bindings = encode(bindings);
  if (Number.isInteger(rows)) p.rows = rows;
  if (error) p.error = String(error && error.message ? error.message : error);
  emit("sql.query", p, error ? { level: "error" } : undefined, undefined, site);
}

/** Wraps a query method that takes (text | {text, values}, values?, callback?) or returns a promise. */
function wrapQuery(proto, method, conn, textOf, rowsOf) {
  const original = proto[method];
  if (typeof original !== "function" || original.__glint) return;
  const patched = function (...args) {
    if (isOff()) return original.apply(this, args);
    let text, values;
    try {
      [text, values] = textOf(args);
    } catch {
      return original.apply(this, args);
    }
    if (!text) return original.apply(this, args);
    let site = where();
    if (!site.file && current().sqlSite) site = current().sqlSite; // called from a pool
    const t0 = now();
    const done = (err, res) => {
      try {
        sql(text, values, conn, now() - t0, err ? undefined : rowsOf(res), err, site);
      } catch {
        // ignore
      }
    };
    const cb = args.length && typeof args[args.length - 1] === "function" ? args.length - 1 : -1;
    if (cb >= 0) {
      const user = args[cb];
      args[cb] = function (err, res) {
        done(err, res);
        return user.apply(this, arguments);
      };
      return original.apply(this, args);
    }
    const out = original.apply(this, args);
    if (out && typeof out.then === "function") {
      out.then((r) => done(null, r), (e) => done(e));
    } else if (out && typeof out.once === "function") {
      out.once("end", () => done(null, null));
      out.once("error", (e) => done(e));
    }
    return out;
  };
  patched.__glint = true;
  proto[method] = patched;
}

/** Pools run the query later, from a callback: remember the app line that asked for it. */
function wrapPool(proto, method) {
  const original = proto && proto[method];
  if (typeof original !== "function" || original.__glint) return;
  const patched = function (...args) {
    if (isOff()) return original.apply(this, args);
    const site = where();
    return withContext({ ...current(), sqlSite: site }, () => original.apply(this, args));
  };
  patched.__glint = true;
  proto[method] = patched;
}

function patchPg(pg) {
  const Client = pg && (pg.Client || (pg.default && pg.default.Client));
  if (!Client) return;
  const Pool = pg.Pool || (pg.default && pg.default.Pool);
  if (Pool) wrapPool(Pool.prototype, "query");
  wrapQuery(Client.prototype, "query", "pg", (a) => (typeof a[0] === "string" ? [a[0], Array.isArray(a[1]) ? a[1] : undefined] : [a[0] && a[0].text, a[0] && a[0].values]), (r) => (r && Number.isInteger(r.rowCount) ? r.rowCount : undefined));
}

function patchMysql2(mysql) {
  const textOf = (a) => (typeof a[0] === "string" ? [a[0], Array.isArray(a[1]) ? a[1] : undefined] : [a[0] && a[0].sql, a[0] && a[0].values]);
  const rowsOf = (r) => (Array.isArray(r) ? r.length : r && Number.isInteger(r.affectedRows) ? r.affectedRows : undefined);
  if (mysql && mysql.Pool) {
    wrapPool(mysql.Pool.prototype, "query");
    wrapPool(mysql.Pool.prototype, "execute");
  }
  for (const C of [mysql && mysql.Connection, mysql && mysql.PoolConnection]) {
    if (!C) continue;
    wrapQuery(C.prototype, "query", "mysql2", textOf, rowsOf);
    wrapQuery(C.prototype, "execute", "mysql2", textOf, rowsOf);
  }
}

function patchSqlite(sqlite) {
  const S = sqlite && sqlite.StatementSync;
  const D = sqlite && sqlite.DatabaseSync;
  if (!S || S.prototype.__glint) return;
  S.prototype.__glint = true;
  for (const m of ["run", "get", "all"]) {
    const original = S.prototype[m];
    S.prototype[m] = function (...args) {
      if (isOff()) return original.apply(this, args);
      const site = where();
      const t0 = now();
      try {
        const r = original.apply(this, args);
        sql(this.sourceSQL, args, "sqlite", now() - t0, m === "all" ? r.length : m === "run" ? r && Number(r.changes) : r ? 1 : 0, null, site);
        return r;
      } catch (e) {
        sql(this.sourceSQL, args, "sqlite", now() - t0, undefined, e, site);
        throw e;
      }
    };
  }
  if (D) {
    const exec = D.prototype.exec;
    D.prototype.exec = function (text) {
      if (isOff()) return exec.apply(this, arguments);
      const site = where();
      const t0 = now();
      try {
        const r = exec.apply(this, arguments);
        sql(text, undefined, "sqlite", now() - t0, undefined, null, site);
        return r;
      } catch (e) {
        sql(text, undefined, "sqlite", now() - t0, undefined, e, site);
        throw e;
      }
    };
  }
}

// better-sqlite3 (native, synchronous): Database.prepare and exec, and the run, get, all and
// iterate of every statement it prepares. The statement's SQL is kept from prepare, so a statement
// that fails to prepare reports its SQL too.
const betterSqliteSql = new WeakMap();

function patchBetterSqlite(mod) {
  const D = mod && (mod.default || mod);
  if (typeof D !== "function" || D.prototype.__glint) return;
  const P = D.prototype;
  Object.defineProperty(P, "__glint", { value: true });
  const prepare = P.prepare;
  P.prepare = function (text, ...rest) {
    if (isOff()) return prepare.call(this, text, ...rest);
    const site = where();
    const t0 = now();
    let stmt;
    try {
      stmt = prepare.call(this, text, ...rest);
    } catch (e) {
      sql(text, undefined, "sqlite", now() - t0, undefined, e, site);
      throw e;
    }
    try {
      if (stmt && typeof stmt === "object") {
        betterSqliteSql.set(stmt, String(text));
        patchStatement(Object.getPrototypeOf(stmt));
      }
    } catch {
      // ignore
    }
    return stmt;
  };
  const exec = P.exec;
  P.exec = function (text) {
    if (isOff()) return exec.apply(this, arguments);
    const site = where();
    const t0 = now();
    try {
      const r = exec.apply(this, arguments);
      sql(text, undefined, "sqlite", now() - t0, undefined, null, site);
      return r;
    } catch (e) {
      sql(text, undefined, "sqlite", now() - t0, undefined, e, site);
      throw e;
    }
  };
}

function patchStatement(S) {
  if (!S || Object.prototype.hasOwnProperty.call(S, "__glint")) return;
  Object.defineProperty(S, "__glint", { value: true });
  for (const m of ["run", "get", "all", "iterate"]) {
    const original = S[m];
    if (typeof original !== "function") continue;
    S[m] = function (...args) {
      if (isOff()) return original.apply(this, args);
      const site = where();
      const t0 = now();
      // Statements better-sqlite3 prepares itself (a transaction's BEGIN and COMMIT) were not seen
      // by prepare; their source still names the SQL.
      const text = betterSqliteSql.get(this) ?? (typeof this.source === "string" ? this.source : "");
      const bindings = args.length === 1 && Array.isArray(args[0]) ? args[0] : args;
      try {
        const r = original.apply(this, args);
        const rows = m === "all" ? r.length : m === "run" ? Number(r && r.changes) : m === "get" ? (r === undefined ? 0 : 1) : undefined;
        sql(text, bindings, "sqlite", now() - t0, rows, null, site);
        return r;
      } catch (e) {
        sql(text, bindings, "sqlite", now() - t0, undefined, e, site);
        throw e;
      }
    };
  }
}

// Prisma (@prisma/client) runs its queries in its own engine, so the pg and mysql2 patches never
// see them. Its log events give each statement (SQL, parameters, time) but no app line, and the
// hooks of $extends run in a later microtask, without the caller's frames. So the app line is taken
// when the client method is called (a Proxy around the models and the raw query methods), and
// each query is recorded when its operation settles, with the operation's error on its last one.
// A client given a driver adapter is left alone: its queries already pass through pg or
// better-sqlite3, and recording them here too would count each one twice.
const PRISMA_RAW = ["$queryRaw", "$executeRaw", "$queryRawUnsafe", "$executeRawUnsafe"];
const PRISMA_WRITE_ROWS = new Set(["findUnique", "findFirst", "create", "update", "delete", "upsert"]);

function withQueryLog(options) {
  const log = Array.isArray(options.log) ? options.log : [];
  const wanted = log.some((l) => l && typeof l === "object" && l.level === "query" && l.emit === "event");
  if (wanted) return options;
  return { ...options, log: [...log, { emit: "event", level: "query" }] };
}

function patchPrisma(mod) {
  const Base = mod && mod.PrismaClient;
  if (typeof Base !== "function" || Base.__glint) return;
  const Patched = class PrismaClient extends Base {
    constructor(options, ...rest) {
      const given = options !== undefined && options !== null;
      const skip = isOff() || (given && (typeof options !== "object" || !!options.adapter));
      super(skip ? options : withQueryLog(given ? options : {}), ...rest);
      if (skip) return;
      try {
        return instrumentPrisma(this);
      } catch {
        return undefined; // the client as Prisma made it
      }
    }
  };
  Object.defineProperty(Patched, "__glint", { value: true });
  try {
    mod.PrismaClient = Patched;
  } catch {
    // a read-only export: nothing is recorded
  }
}

/** Prisma's message runs to a code excerpt; the reason is its last line, the code is its P-number. */
function prismaError(e) {
  const reason = String((e && e.message) || e).trim().split("\n").pop();
  const code = e && typeof e.code === "string" ? `${e.code}: ` : "";
  return Object.assign(new Error(`${code}${reason}`), { code: e && e.code });
}

function instrumentPrisma(client) {
  const inflight = []; // operations running now, oldest first
  const calls = new Map(); // "model.operation" or "$queryRaw" -> app lines of calls not yet run
  const pending = (key) => {
    const q = calls.get(key);
    return q && q.length ? q.shift() : undefined;
  };
  const note = (key) => {
    try {
      const site = where();
      let q = calls.get(key);
      if (!q) calls.set(key, (q = []));
      if (q.length < 100) q.push(site);
    } catch {
      // never break the app
    }
  };
  const rowsOf = (out, op) => {
    if (Array.isArray(out)) return out.length;
    if (op === "$executeRaw" || op === "$executeRawUnsafe") return typeof out === "number" ? out : undefined;
    if (out && typeof out === "object" && Number.isInteger(out.count)) return out.count;
    if (PRISMA_WRITE_ROWS.has(op)) return out ? 1 : 0;
    return typeof out === "number" ? 1 : undefined;
  };
  let lastTransaction = {};
  const track = async (key, op, query, args) => {
    const entry = { site: pending(key) || where(), statements: [] };
    inflight.push(entry);
    let out;
    let failure = null;
    try {
      out = await query(args);
      return out;
    } catch (e) {
      failure = e;
      throw e;
    } finally {
      try {
        const at = inflight.indexOf(entry);
        if (at >= 0) inflight.splice(at, 1);
        const single = entry.statements.length === 1 && !failure ? rowsOf(out, op) : undefined;
        entry.statements.forEach((s, i) => {
          const last = i === entry.statements.length - 1;
          sql(s.sql, s.bindings, "prisma", s.ms, single, failure && last ? prismaError(failure) : null, entry.site);
        });
      } catch {
        // never break the app
      }
    }
  };
  client.$on("query", (e) => {
    try {
      let bindings;
      if (typeof e.params === "string") bindings = JSON.parse(e.params);
      else bindings = e.params;
      const statement = { sql: e.query, bindings, ms: Number(e.duration) || 0 };
      const entry = inflight[0];
      if (entry) entry.statements.push(statement);
      // BEGIN and COMMIT are run by Prisma itself: they belong to the $transaction call.
      else sql(statement.sql, statement.bindings, "prisma", statement.ms, undefined, null, /^(BEGIN|COMMIT|ROLLBACK)\b/i.test(statement.sql) ? lastTransaction : {});
    } catch {
      // never break the app
    }
  });
  const hooks = {
    query: {
      $allModels: {
        $allOperations({ model, operation, args, query }) {
          return track(`${model}.${operation}`.toLowerCase(), operation, query, args);
        },
      },
    },
  };
  for (const name of PRISMA_RAW) {
    hooks.query[name] = function ({ args, query }) {
      return track(name.toLowerCase(), name, query, args);
    };
  }
  const extended = client.$extends(hooks);
  // The proxy's target inherits from the client, so the proxy has no property of its own that
  // would pin what a read must return (Prisma's own $on is one of those).
  const wrap = (target) =>
    new Proxy(Object.create(target), {
      get(_, key) {
        const t = target;
        const value = Reflect.get(t, key);
        if (typeof key !== "string") return value;
        // Extended clients have no $on: the listeners belong to the client Prisma made.
        if (key === "$on") return (...params) => client.$on(...params);
        if (PRISMA_RAW.includes(key) && typeof value === "function") {
          return (...params) => {
            note(key.toLowerCase());
            return value.apply(t, params);
          };
        }
        if (key === "$transaction" && typeof value === "function") {
          return (arg, ...rest) => {
            try {
              lastTransaction = where();
            } catch {
              lastTransaction = {};
            }
            if (typeof arg !== "function") return value.call(t, arg, ...rest);
            return value.call(t, (tx) => arg(wrapDelegates(tx)), ...rest);
          };
        }
        if (key.startsWith("$") || !value || typeof value !== "object") return value;
        return wrapDelegate(value, key);
      },
    });
  const wrapDelegates = (c) => wrap(c);
  const wrapDelegate = (delegate, model) =>
    new Proxy(Object.create(delegate), {
      get(_, method) {
        const t = delegate;
        const f = Reflect.get(t, method);
        if (typeof f !== "function" || typeof method !== "string") return f;
        return (...params) => {
          note(`${model}.${method}`.toLowerCase());
          return f.apply(t, params);
        };
      },
    });
  return wrapDelegates(extended);
}

const PACKAGES = { pg: patchPg, mysql2: patchMysql2, "better-sqlite3": patchBetterSqlite, "@prisma/client": patchPrisma };

async function patchModules() {
  const Module = (await import("node:module")).default;
  const { createRequire } = Module;
  let busy = false;
  const seen = new Set();
  const onResolve = (specifier, url) => {
    if (busy) return;
    if (specifier === "node:sqlite" || specifier === "sqlite") {
      if (!seen.has("sqlite")) {
        seen.add("sqlite");
        patchSqlite(process.getBuiltinModule ? process.getBuiltinModule("node:sqlite") : null);
      }
      return;
    }
    const logger = specifier === "pino" ? "pino" : specifier === "winston" ? "winston" : /^electron-log(\/main)?$/.test(specifier) ? "electron-log" : null;
    if (logger) {
      if (!url || !url.startsWith("file:") || seen.has(url)) return;
      seen.add(url);
      busy = true;
      try {
        const req = createRequire(url);
        const path = new URL(url).pathname;
        if (logger === "pino") patchPino(req(path), req);
        else if (logger === "winston") patchWinston(req);
        else patchElectronLog(req(path));
      } catch {
        // a version we do not know: its errors stay in its own output
      } finally {
        busy = false;
      }
      return;
    }
    const name = specifier.startsWith("mysql2") ? "mysql2" : Object.hasOwn(PACKAGES, specifier) ? specifier : null;
    if (!name || seen.has(url) || !url || !url.startsWith("file:")) return;
    seen.add(url);
    busy = true;
    try {
      // Load it now (CommonJS: the import that follows gets this same object) and patch it.
      const path = decodeURIComponent(new URL(url).pathname);
      PACKAGES[name](createRequire(url)(name === "mysql2" ? path.replace(/promise\.js$/, "index.js") : path));
    } catch {
      // a version we do not know: no SQL, nothing else changes
    } finally {
      busy = false;
    }
  };
  if (typeof Module.registerHooks === "function") {
    Module.registerHooks({
      resolve(specifier, context, next) {
        const r = next(specifier, context);
        try {
          onResolve(specifier, r && r.url);
        } catch {
          // ignore
        }
        return r;
      },
    });
  } else {
    // Older Node: require() only.
    const load = Module._load;
    Module._load = function (request, parent) {
      const out = load.apply(this, arguments);
      try {
        if (request === "pg") patchPg(out);
        else if (request === "mysql2" || request === "mysql2/promise") patchMysql2(load.call(this, "mysql2", parent));
        else if (request === "node:sqlite") patchSqlite(out);
        else if (request === "pino") patchPino(out, Module.createRequire(Module._resolveFilename(request, parent)));
        else if (request === "winston") patchWinston(Module.createRequire(Module._resolveFilename(request, parent)));
        else if (request === "electron-log" || request === "electron-log/main") patchElectronLog(out);
        else if (request === "better-sqlite3") patchBetterSqlite(out);
        else if (request === "@prisma/client") patchPrisma(out);
      } catch {
        // ignore
      }
      return out;
    };
  }
}

/** Called once by the global shim. Never throws. */
export async function install() {
  if (installed || typeof process === "undefined" || isOff()) return;
  installed = true;
  try {
    const http = await import("node:http");
    const https = await import("node:https");
    patchServers(http.default || http);
    patchServers(https.default || https);
    patchConsole();
    patchFetch();
    await patchModules();
  } catch {
    // a debugging aid never changes what the program does
  }
}

export { reportError, appSite, componentOf };
