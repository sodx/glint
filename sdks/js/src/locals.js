// The values a failing frame held (`frames[i].vars`, PROTOCOL.md), for Node in development.
//
// JavaScript errors carry no variables, so this asks V8 through an inspector session on this
// thread: it pauses on exceptions thrown in the program's own code (not node_modules, not Node's
// internals, not this SDK), reads the local scope of the innermost two such frames as short
// previews, attaches them to the error under Symbol.for("glint.vars"), and resumes at once. The
// same-thread session answers synchronously, so the pause lasts well under a millisecond.
//
// It never throws and never pauses for long: past 200 exceptions in a second (exceptions as control
// flow) it pauses only on uncaught ones for five seconds. It stays off with GLINT_LOCALS=0, in production, when
// an inspector is already attached (a developer's debugger) or in worker threads.
export const VARS = Symbol.for("glint.vars");
const TOTAL = 300;
const ONE = 160;
const SECRET = /pass|pwd|secret|token|api_?key|auth(?!ors?(?![a-z]))|cookie|session|credential|private|dsn|csrf|xsrf/i;
const MAX_PER_SECOND = 200;

// Previews and native code. To build an object's preview V8 calls every getter that has no script
// behind it: built-ins (Map size, a typed array's length) and also the accessors of native addons
// (better-sqlite3, sharp, bcrypt, ...). Such a getter runs while the program is paused inside a
// throw; when it throws in turn, N-API cannot raise the error and aborts the whole process. So the
// locals are read without previews, and each object gets one only after this check, run in the
// program, finds no such getter where a preview would call it: on the object and its prototypes
// (built-in prototypes are fine), and on the first entries of a Map or Set, which are previewed
// too. Objects whose preview V8 builds from places JavaScript cannot see (WeakMap and WeakSet
// entries, iterators, proxies' targets) get no preview. Without one a value is its class name.
// The check only reads property descriptors: it calls no getter and no trap.
const NO_PREVIEW = new Set(["proxy", "weakmap", "weakset", "iterator"]);
const ENTRIES = 8; // V8 previews 5
const SAFE_PREVIEW = `(() => {
  const own = Reflect.ownKeys, desc = Object.getOwnPropertyDescriptor, protoOf = Object.getPrototypeOf;
  const source = Function.prototype.toString, isArray = Array.isArray, isView = ArrayBuffer.isView;
  const mapEntries = Map.prototype.entries, setValues = Set.prototype.values;
  const builtIn = new Set();
  for (const C of [Object, Function, Array, Map, Set, Date, RegExp, Error, Promise, ArrayBuffer, DataView, Boolean, Number, String, Symbol, BigInt, WeakRef]) {
    if (C) builtIn.add(C.prototype);
  }
  builtIn.add(protoOf(Uint8Array.prototype));
  if (typeof Iterator === "function") builtIn.add(Iterator.prototype);
  let types = null;
  try {
    types = process.getBuiltinModule("node:util").types;
  } catch (e) {}
  const native = (f) => typeof f === "function" && source.call(f).endsWith("[native code] }");
  const plain = (o) => {
    if (o === null || (typeof o !== "object" && typeof o !== "function")) return true;
    let p = o;
    for (let level = 0; p !== null; level++) {
      if (level > 32 || (types && types.isProxy(p))) return false;
      if (!builtIn.has(p) && !(p === o && (isArray(o) || isView(o)))) {
        for (const k of own(p)) {
          const d = desc(p, k);
          if (d && native(d.get)) return false;
        }
      }
      p = protoOf(p);
    }
    return true;
  };
  return function (o, subtype) {
    try {
      if (!plain(o)) return undefined;
      if (subtype === "map" || subtype === "set") {
        const it = (subtype === "map" ? mapEntries : setValues).call(o);
        for (let i = 0; i < ${ENTRIES}; i++) {
          const n = it.next();
          if (n.done) break;
          if (subtype === "map" ? !plain(n.value[0]) || !plain(n.value[1]) : !plain(n.value)) return undefined;
        }
      }
      return o;
    } catch (e) {
      return undefined;
    }
  };
})()`;

function isApp(url, sdkDir) {
  if (!url || !url.startsWith("file://")) return false;
  return !/\/node_modules\//.test(url) && !url.startsWith(sdkDir);
}

function clip(s) {
  return s.length <= ONE ? s : s.slice(0, ONE - 1) + "…";
}

/** A RemoteObject (with its preview) as a short repr. */
export function short(v) {
  if (!v) return "undefined";
  switch (v.type) {
    case "undefined":
      return "undefined";
    case "string":
      return clip(JSON.stringify(String(v.value).slice(0, ONE)));
    case "number":
    case "boolean":
    case "bigint":
      return clip(String(v.unserializableValue ?? v.description ?? v.value));
    case "symbol":
      return clip(v.description || "Symbol()");
    case "function":
      return null;
    case "object": {
      if (v.subtype === "null") return "null";
      const p = v.preview;
      if (!p || !p.properties) return clip(v.description || v.className || "Object");
      const parts = p.properties.slice(0, 8).map((x) => {
        const val = SECRET.test(x.name) ? "[redacted]" : x.type === "string" ? JSON.stringify(x.value) : x.value ?? x.type;
        return v.subtype === "array" ? val : `${x.name}: ${val}`;
      });
      const more = p.overflow || p.properties.length > 8 ? ", …" : "";
      if (v.subtype === "array") return clip(`[${parts.join(", ")}${more}]`);
      const name = v.className && v.className !== "Object" ? v.className + " " : "";
      return clip(`${name}{${parts.join(", ")}${more}}`);
    }
    default:
      return clip(v.description || v.type);
  }
}

/** `inspector` and `isMainThread` come from the caller (node:inspector, node:worker_threads), so
 * this module imports nothing and loads in any runtime. */
export function installLocals({ inspector, isMainThread, sdkUrl }) {
  try {
    if (process.env.GLINT_LOCALS === "0" || !isMainThread) return;
    if (!inspector || inspector.url()) return;
    const sdkDir = sdkUrl.slice(0, sdkUrl.lastIndexOf("/") + 1);
    const session = new inspector.Session();
    session.connect();
    const post = (method, params) => {
      let out;
      let err;
      session.post(method, params, (e, r) => {
        err = e;
        out = r;
      });
      if (err) throw err;
      return out;
    };
    // CallFrame.url is empty in recent Node: script URLs come from scriptParsed.
    const urls = new Map();
    session.on("Debugger.scriptParsed", ({ params }) => {
      if (params.url && params.url.startsWith("file://")) urls.set(params.scriptId, params.url);
    });
    // The check, made once before the program runs (so with the built-ins as they come), and kept
    // in its own object group until the process ends. Without it no object gets a preview.
    let check = null;
    try {
      check = post("Runtime.evaluate", { expression: SAFE_PREVIEW, objectGroup: "glint-locals", silent: true }).result?.objectId || null;
    } catch {
      // values stay class names
    }
    const withPreview = (v) => {
      if (!check || !v || v.type !== "object" || !v.objectId || NO_PREVIEW.has(v.subtype)) return v;
      try {
        const r = post("Runtime.callFunctionOn", {
          objectId: check,
          functionDeclaration: "function (o, subtype) { return this(o, subtype); }",
          arguments: [{ objectId: v.objectId }, { value: v.subtype }],
          objectGroup: "glint-pause",
          generatePreview: true,
          silent: true,
        }).result;
        return r && r.type === "object" && r.preview ? r : v;
      } catch {
        return v;
      }
    };
    post("Debugger.enable");
    post("Debugger.setPauseOnExceptions", { state: "all" });
    let second = 0;
    let count = 0;
    let off = false;
    session.on("Debugger.paused", ({ params }) => {
      try {
        if ((params.reason !== "exception" && params.reason !== "promiseRejection") || !params.data?.objectId) return;
        const now = Math.floor(Date.now() / 1000);
        if (now !== second) {
          second = now;
          count = 0;
        }
        if (!off && ++count > MAX_PER_SECOND) {
          // Exceptions as control flow: each pause costs about 65 µs, so for a few seconds pause
          // only on uncaught ones (the crash this is for), then look at every exception again.
          off = true;
          post("Debugger.setPauseOnExceptions", { state: "uncaught" });
          const t = setTimeout(() => {
            off = false;
            try {
              post("Debugger.setPauseOnExceptions", { state: "all" });
            } catch {
              // session gone
            }
          }, 5000);
          if (t.unref) t.unref();
          return;
        }
        const urlOf = (f) => f.url || urls.get(f.location.scriptId) || "";
        const app = params.callFrames.filter((f) => isApp(urlOf(f), sdkDir)).slice(0, 2);
        if (!app.length) return;
        let budget = TOTAL;
        const captured = [];
        for (const f of app) {
          const local = f.scopeChain.find((s) => s.type === "local");
          if (!local?.object?.objectId) continue;
          const props = post("Runtime.getProperties", { objectId: local.object.objectId, ownProperties: true, generatePreview: false }).result || [];
          const vars = {};
          for (const p of props) {
            if (p.name === "this" || p.name.startsWith("__")) continue;
            const r = SECRET.test(p.name) ? "[redacted]" : short(withPreview(p.value));
            if (r == null) continue;
            const cost = p.name.length + r.length + 2;
            if (cost > budget) break;
            vars[p.name] = r;
            budget -= cost;
          }
          if (Object.keys(vars).length) captured.push({ url: urlOf(f), line: f.location.lineNumber + 1, vars });
        }
        if (!captured.length) return;
        post("Runtime.callFunctionOn", {
          objectId: params.data.objectId,
          functionDeclaration:
            "function (v) { try { if (!Object.prototype.hasOwnProperty.call(this, Symbol.for('glint.vars'))) Object.defineProperty(this, Symbol.for('glint.vars'), { value: v, enumerable: false, configurable: true }); } catch (e) {} }",
          arguments: [{ value: captured }],
        });
      } catch {
        // never in the way
      } finally {
        try {
          if (check) post("Runtime.releaseObjectGroup", { objectGroup: "glint-pause" });
        } catch {
          // nothing to release
        }
        try {
          post("Debugger.resume");
        } catch {
          // already running
        }
      }
    });
  } catch {
    // no inspector here: no values, nothing else changes
  }
}

/** Puts captured vars on the matching parsed frames (same file and line). */
export function attachVars(err, frames, toPath) {
  try {
    const got = err && err[VARS];
    if (!Array.isArray(got)) return;
    for (const c of got) {
      const file = toPath(c.url);
      const f = frames.find((x) => x.file === file && x.line === c.line && !x.vars);
      if (f) f.vars = c.vars;
    }
  } catch {
    // never in the way
  }
}
