// Glint for React Native through Metro: one line in metro.config.js, no code in the app.
//
//   const { withGlint } = require("glint-sdk/metro");
//   module.exports = withGlint(getDefaultConfig(__dirname));
//
// - Development bundles get Glint's device module (react-native-core.js) appended to React
//   Native's InitializeCore, so it runs before your index.js and sees errors from the first line.
//   Release bundles are left exactly as they were: the transformer adds nothing when dev is false.
// - Bundling errors (syntax errors, imports that do not resolve: the red box) are sent to glintd
//   from Metro itself, with the file and line.
// - Android devices attached over adb get `adb reverse tcp:23600 tcp:23600`, as React Native
//   does for Metro's port.
// - A phone on Wi-Fi asks Metro (`GET /glint/devices`) whether glintd's phones listener is on
//   (`glint devices on`), and for its port and this session's token. Metro asks glintd each time,
//   so turning it on or off needs no restart.
//
// Options: project (default: the git repository of the files), url (glintd as Metro reaches it,
// default GLINT_URL or http://127.0.0.1:23600), deviceUrl (glintd as the app reaches it, when the
// automatic choice is wrong), adbReverse (default true), enabled (default true unless
// GLINT_ENABLED=0).
"use strict";

const fs = require("fs");
const os = require("os");
const path = require("path");
const { execFileSync } = require("child_process");

const CORE = path.join(__dirname, "react-native-core.js");
const TRANSFORMER = path.join(__dirname, "metro-transformer.cjs");
const ENV = "GLINT_RN_METRO";
const SDK = "glint-metro/0.2.10";

function withGlint(config = {}, options = {}) {
  if (options.enabled === false || process.env.GLINT_ENABLED === "0") return config;
  const projectRoot = config.projectRoot || process.cwd();
  const url = String(options.url || process.env.GLINT_URL || "http://127.0.0.1:23600").replace(/\/+$/, "");
  const project = options.project || process.env.GLINT_PROJECT || undefined;
  const port = Number((url.match(/:(\d+)$/) || [])[1]) || 23600;
  const device = { cwd: projectRoot, port };
  if (project) device.project = project;
  if (options.deviceUrl) device.url = String(options.deviceUrl);

  const transformer = config.transformer || {};
  const already = transformer.babelTransformerPath === TRANSFORMER;
  const upstream = already ? JSON.parse(process.env[ENV] || "{}").upstream : transformer.babelTransformerPath || defaultTransformer(projectRoot);
  if (!upstream) {
    console.warn("glint: no Babel transformer found for Metro; React Native reporting is off");
    return config;
  }
  const core = fs.realpathSync(CORE);
  // Read by the transformer in Metro's workers, which inherit this process's environment.
  process.env[ENV] = JSON.stringify({ upstream, core, device, url, project, cwd: projectRoot });

  // Metro only bundles files it watches: the SDK may live outside the project (~/.glint/sdk/js
  // or a linked checkout).
  const sdkDir = path.dirname(path.dirname(core));
  const inside = (dir, root) => !path.relative(root, dir).startsWith("..") && !path.isAbsolute(path.relative(root, dir));
  const watchFolders = [...(config.watchFolders || [])];
  if (!inside(sdkDir, projectRoot) && !watchFolders.some((w) => inside(sdkDir, w))) watchFolders.push(sdkDir);

  const server = config.server || {};
  const enhance = server.enhanceMiddleware;
  const reporter = config.reporter;
  const report = errorReporter({ url, project, cwd: projectRoot });
  // Syntax errors are sent by the transformer, which sees them for bundles and Fast Refresh
  // alike; Metro itself sends the rest (imports that do not resolve, and so on).
  const reportResolution = (err) => {
    if (!transformError(err)) report(err);
  };

  if (options.adbReverse !== false) adbReverse(port);
  if (!already && options.quiet !== true) {
    console.log(`glint: React Native development builds report to glintd (${url} from this Mac); release builds are left alone`);
  }

  return {
    ...config,
    watchFolders,
    transformer: { ...transformer, babelTransformerPath: TRANSFORMER },
    server: {
      ...server,
      enhanceMiddleware: already
        ? enhance
        : (middleware, metro) => {
            const inner = enhance ? enhance(middleware, metro) : middleware;
            return (req, res, next) => {
              if (String(req.url || "").split("?")[0] === "/glint/devices") return phones(url, res);
              if (/\.bundle(\?|$)/.test(String(req.url || ""))) watchBundle(res, reportResolution);
              return inner(req, res, next);
            };
          },
    },
    reporter:
      reporter && typeof reporter.update === "function" && !already
        ? {
            ...reporter,
            update(event) {
              try {
                if (event && event.type === "bundling_error" && event.error) reportResolution(event.error);
              } catch {
                // ignore
              }
              return reporter.update(event);
            },
          }
        : reporter,
  };
}

function defaultTransformer(root) {
  for (const name of ["@expo/metro-config/babel-transformer", "@react-native/metro-babel-transformer", "metro-react-native-babel-transformer", "metro-babel-transformer"]) {
    try {
      return require.resolve(name, { paths: [root] });
    } catch {
      // next
    }
  }
  return undefined;
}

/** The phones listener's state for an app on Wi-Fi: port and token while it is on. glintd gives
    the token to programs on this Mac only; Metro passes it on to the apps it serves, so anyone
    who can reach Metro can read it while the listener is on (docs/capture.md). */
function phones(url, res) {
  const reply = (body) => {
    res.writeHead(200, { "content-type": "application/json", "cache-control": "no-store" });
    res.end(JSON.stringify(body));
  };
  if (typeof fetch !== "function") return reply({ enabled: false });
  fetch(url + "/v1/devices", { headers: { "x-glint": "1" }, signal: AbortSignal.timeout ? AbortSignal.timeout(2000) : undefined })
    .then((r) => r.json())
    .then((d) => reply(d && d.enabled ? { enabled: true, port: d.port, token: d.token } : { enabled: false }))
    .catch(() => reply({ enabled: false }));
}

function adbReverse(port) {
  const home = process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT || path.join(os.homedir(), "Library/Android/sdk");
  const candidates = [path.join(home, "platform-tools", "adb"), "adb"];
  for (const adb of candidates) {
    try {
      const out = execFileSync(adb, ["devices"], { timeout: 3000, stdio: ["ignore", "pipe", "ignore"] }).toString();
      for (const line of out.split("\n").slice(1)) {
        const [id, state] = line.trim().split(/\s+/);
        if (id && state === "device") {
          try {
            execFileSync(adb, ["-s", id, "reverse", `tcp:${port}`, `tcp:${port}`], { timeout: 3000, stdio: "ignore" });
          } catch {
            // an old device or adb: the emulator's 10.0.2.2 still works
          }
        }
      }
      return;
    } catch {
      // not this adb
    }
  }
}

/** Collects the body of a failed bundle response (Metro answers 500 with the error as JSON). */
function watchBundle(res, report) {
  const write = res.write;
  const end = res.end;
  const chunks = [];
  const keep = (c, enc) => {
    if (res.statusCode >= 400 && c && chunks.length < 64) chunks.push(Buffer.isBuffer(c) ? c : Buffer.from(String(c), typeof enc === "string" ? enc : "utf8"));
  };
  res.write = function (c, enc, ...rest) {
    keep(c, enc);
    return write.call(this, c, enc, ...rest);
  };
  res.end = function (c, enc, ...rest) {
    keep(typeof c === "function" ? undefined : c, enc);
    if (res.statusCode >= 400) {
      try {
        const body = JSON.parse(Buffer.concat(chunks).toString("utf8"));
        if (body && (body.message || body.type)) report(body);
      } catch {
        // not Metro's JSON
      }
    }
    return end.call(this, c, enc, ...rest);
  };
}

const RUN = "metro-" + process.pid + "-" + Date.now().toString(36);

/** A function that sends one bundling error to glintd; the same error is sent once per 5 s. */
function errorReporter({ url, project, cwd }) {
  const recent = new Map();
  return (err) => {
    try {
      const e = bundlingError(err, cwd);
      const key = `${e.payload.class}|${e.payload.message}|${e.origin.file}|${e.origin.line}`;
      const now = Date.now();
      if (recent.has(key) && now - recent.get(key) < 5000) return;
      recent.set(key, now);
      if (recent.size > 50) recent.delete(recent.keys().next().value);
      if (project) e.project = project;
      send(url, [e]);
    } catch {
      // never break Metro
    }
  };
}

const transformError = (err) => !!err && (err.type === "TransformError" || err.name === "SyntaxError" || /^SyntaxError\b/.test(String(err.message)));

/** Metro's and Babel's error shapes to one core.exception. */
function bundlingError(err, cwd) {
  const firstLine = (s) => String(s || "").split("\n").find((l) => l.trim()) || "";
  let file = err.filename || err.fileName || (err.loc && err.loc.filename) || err.originModulePath || undefined;
  let line = err.lineNumber || (err.loc && err.loc.line) || undefined;
  let col = err.column !== undefined ? err.column : err.loc && err.loc.column;
  let message = firstLine(err.errors && err.errors[0] && err.errors[0].description) || firstLine(err.message);
  message = message.replace(/^SyntaxError: /, "");
  // Babel: "/path/App.js: Unexpected token (3:10)"
  const m = message.match(/^(\/[^:]+|[A-Za-z]:\\[^:]+): (.*?)(?: \((\d+):(\d+)\))?$/);
  if (m) {
    file = file || m[1];
    message = m[2];
    if (m[3] && !line) {
      line = Number(m[3]);
      col = Number(m[4]);
    }
  }
  if (file && !path.isAbsolute(file)) file = path.resolve(cwd, file);
  if (err.targetModuleName) {
    // "Unable to resolve module ./x from /path/App.js: …": the import's own line, found in the file.
    message = `Unable to resolve module ${err.targetModuleName}`;
    if (file && !line) {
      try {
        const lines = fs.readFileSync(file, "utf8").split("\n");
        const at = lines.findIndex((l) => l.includes(`"${err.targetModuleName}"`) || l.includes(`'${err.targetModuleName}'`));
        if (at >= 0) {
          line = at + 1;
          col = lines[at].indexOf(err.targetModuleName);
        }
      } catch {
        // unreadable: no line
      }
    }
  }
  const cls = transformError(err) ? "SyntaxError" : String(err.type || err.name || "BundlingError");
  const origin = { lang: "js", runtime: "metro", sdk: SDK, cwd, pid: process.pid };
  if (file) origin.file = file;
  if (line) origin.line = Number(line);
  if (col !== undefined && col !== null) origin.col = Number(col);
  const payload = { class: cls, message: message || "bundling failed" };
  if (file) payload.frames = [{ file, line: origin.line, col: origin.col }];
  return { id: "m-" + Date.now().toString(36) + Math.random().toString(36).slice(2, 10), ts: new Date().toISOString(), run: RUN, kind: "core.exception", payload, origin, meta: { label: "bundle" } };
}

function send(url, events) {
  if (typeof fetch !== "function") return;
  fetch(url + "/v1/events", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(events), signal: AbortSignal.timeout ? AbortSignal.timeout(3000) : undefined }).catch(() => {});
}

module.exports = { withGlint, errorReporter, ENV };
