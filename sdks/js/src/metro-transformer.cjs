// Metro's Babel transformer with Glint: set by withGlint() (metro.cjs), it hands every file to the
// transformer that was configured before, and in development bundles only appends Glint's device
// module to React Native's InitializeCore. Syntax errors it sees go to glintd too.
"use strict";

const fs = require("fs");
const path = require("path");
const { ENV, errorReporter } = require("./metro.cjs");

function settings() {
  try {
    const s = JSON.parse(process.env[ENV] || "");
    if (s && s.upstream) return s;
  } catch {
    // withGlint() did not run in this process's parent: use the usual transformer
  }
  const root = process.cwd();
  for (const name of ["@expo/metro-config/babel-transformer", "@react-native/metro-babel-transformer", "metro-react-native-babel-transformer", "metro-babel-transformer"]) {
    try {
      return { upstream: require.resolve(name, { paths: [root] }), core: path.join(__dirname, "react-native-core.js"), device: { cwd: root }, url: "http://127.0.0.1:23600", cwd: root };
    } catch {
      // next
    }
  }
  throw new Error("glint: no Babel transformer for Metro found");
}

const S = settings();
const upstream = require(S.upstream);
const report = errorReporter({ url: S.url, project: S.project, cwd: S.cwd });
const INITIALIZE_CORE = /[\\/]react-native[\\/]Libraries[\\/]Core[\\/]InitializeCore\.js$/;

/** What is appended to InitializeCore: Glint's module, given React Native's Platform and dev
    server info by paths relative to InitializeCore (only those that exist in this version). */
function injection(filename) {
  const dir = path.dirname(filename);
  const has = (rel) => [".js", ".ios.js", ".android.js", ".native.js"].some((ext) => fs.existsSync(path.join(dir, rel + ext)));
  const deps = [];
  if (has("../Utilities/Platform")) deps.push('Platform:d(require("../Utilities/Platform"))');
  if (has("./Devtools/getDevServer")) deps.push('getDevServer:d(require("./Devtools/getDevServer"))');
  return (
    "\n;(function(){var d=function(m){return m&&m.__esModule&&m.default?m.default:m};" +
    `try{require(${JSON.stringify(S.core)}).install(${JSON.stringify(S.device)},{${deps.join(",")}});}catch(e){}})();\n`
  );
}

function transform(args) {
  let input = args;
  if (args && args.options && args.options.dev && INITIALIZE_CORE.test(args.filename || "")) {
    input = { ...args, src: String(args.src) + injection(args.filename) };
  }
  let out;
  try {
    out = upstream.transform(input);
  } catch (e) {
    note(e, args);
    throw e;
  }
  if (out && typeof out.then === "function") {
    return out.catch((e) => {
      note(e, args);
      throw e;
    });
  }
  return out;
}

function note(e, args) {
  try {
    report(Object.assign(Object.create(null), { message: e && e.message, name: e && e.name, loc: e && e.loc, filename: (e && e.filename) || (args && args.filename && path.resolve(S.cwd, args.filename)), lineNumber: e && e.loc && e.loc.line, column: e && e.loc && e.loc.column }));
  } catch {
    // ignore
  }
}

let coreStamp = "";
try {
  const st = fs.statSync(S.core);
  coreStamp = `${st.size}-${st.mtimeMs}`;
} catch {
  // ignore
}

module.exports = {
  ...upstream,
  transform,
  getCacheKey(...a) {
    const up = typeof upstream.getCacheKey === "function" ? upstream.getCacheKey(...a) : "";
    return ["glint-rn-1", up, S.core, coreStamp, JSON.stringify(S.device)].join("$");
  },
};
