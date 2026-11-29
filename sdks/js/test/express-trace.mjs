// The request trace for Express (docs/design/request-trace.md, sdks/js/src/frameworks.js): runs a
// small Express app in a child process with the Node shim, against a fake glintd that keeps what it
// receives, and checks the call tree (middleware, route, render, error handler, response phases,
// each the parent of what ran in it), the component of every query and exception, the root's
// `components`, that the app's middleware keep their identity, and the off switches. The
// componentOf() cases run without Express. Skips the app part (exit 0) when Express is missing.
//
//   node sdks/js/test/express-trace.mjs                # deps in examples/frameworks/express/node_modules
//   GLINT_EXPRESS_DEPS=/path/with/node_modules node sdks/js/test/express-trace.mjs
//
// The packages come from that folder (npm install there first); nothing is installed here.
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { componentOf } from "../src/frameworks.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const results = [];
const check = (ok, what) => results.push([!!ok, what]);

// ---- whose code: frames innermost first
const fr = (...files) => files.map((file) => ({ file }));
check(componentOf(fr("/p/node_modules/pg/lib/client.js", "/p/src/orders.js", "/p/node_modules/express/lib/router/layer.js")) === "app", "a query pg ran for the app's code is the app's");
check(componentOf(fr("/p/node_modules/pg/lib/client.js", "/p/node_modules/connect-pg-simple/index.js", "/p/src/app.js")) === "package connect-pg-simple", "a query a package asked for is that package's");
check(componentOf(fr("/p/node_modules/@acme/auth/dist/index.js", "/p/src/app.js")) === "package @acme/auth", "a scoped package is named with its scope");
check(componentOf(fr("node:internal/process/task_queues", "/p/node_modules/express/lib/router/index.js", "/p/node_modules/finalhandler/index.js")) === null, "the framework's own frames have no component");
check(componentOf(fr("/p/.next/server/vendor-chunks/lodash.js", "/p/.next/server/app/api/route.js")) === "package lodash", "a package Next.js bundled into vendor-chunks is still that package");
check(componentOf(fr("/p/.next/server/app/api/orders/route.js")) === "app", "Next.js' compiled route is the app's");
check(componentOf([{}, { file: "<anonymous>" }, null]) === null, "frames with no file are skipped, never thrown on");

// ---- the app
const deps = process.env.GLINT_EXPRESS_DEPS ? path.resolve(process.env.GLINT_EXPRESS_DEPS) : path.join(root, "examples/frameworks/express");
let sqlite = null;
try {
  sqlite = process.getBuiltinModule && process.getBuiltinModule("node:sqlite");
} catch {
  sqlite = null;
}
if (!fs.existsSync(path.join(deps, "node_modules/express/package.json")) || !sqlite) {
  finish(`skip the app part: ${sqlite ? `express is not installed in ${deps}` : "node:sqlite is missing (Node 22.13 or later)"}`);
}

const work = fs.mkdtempSync(path.join(os.tmpdir(), "glint-express-"));
// The SDK layout `glint install` writes: global.mjs next to src/ (check.py does the same).
const sdk = path.join(work, "sdk");
fs.mkdirSync(sdk);
fs.symlinkSync(path.join(root, "sdks/js/src"), path.join(sdk, "src"));
fs.copyFileSync(path.join(root, "sdks/global/global.mjs"), path.join(sdk, "global.mjs"));
const shim = `--import=file://${path.join(sdk, "global.mjs")}`;

// node_modules: every installed package by link, plus a third-party middleware that runs a query.
const nm = path.join(work, "node_modules");
fs.mkdirSync(nm);
for (const name of fs.readdirSync(path.join(deps, "node_modules"))) {
  if (!name.startsWith(".") && name !== "glint-test-session") fs.symlinkSync(path.join(deps, "node_modules", name), path.join(nm, name));
}
fs.mkdirSync(path.join(nm, "glint-test-session"));
fs.writeFileSync(path.join(nm, "glint-test-session/package.json"), '{"name":"glint-test-session","version":"1.0.0","main":"index.js"}');
fs.writeFileSync(path.join(nm, "glint-test-session/index.js"), 'module.exports = (db) => function session(req, res, next) { req.sid = db.prepare("select 1 as sid").get(); next(); };\n');

fs.writeFileSync(
  path.join(work, "app.mjs"),
  `import express from "express";
import { DatabaseSync } from "node:sqlite";
import session from "glint-test-session";

const db = new DatabaseSync(":memory:");
db.exec("create table orders (id integer primary key, customer text)");
const app = express();
app.engine("txt", (file, opts, cb) => setTimeout(() => cb(null, "orders: " + opts.n), 3));
app.set("view engine", "txt");
app.set("views", ${JSON.stringify(work)});
function cors(req, res, next) { res.set("x-cors", "1"); next(); }
app.use(cors);
app.use(session(db));
app.use(async function authenticate(req, res, next) { await new Promise((r) => setTimeout(r, 4)); next(); });
const api = express.Router();
api.get("/orders/:customer", async (req, res) => {
  db.prepare("insert into orders (customer) values (?)").run(req.params.customer);
  await new Promise((r) => setTimeout(r, 1));
  res.json({ n: db.prepare("select id from orders where customer = ?").all(req.params.customer).length });
});
app.use("/api", api);
app.get("/page", (req, res) => res.render("orders", { n: 1 }));
app.get("/boom", (req, res) => { const order = {}; res.json({ a: order.customer.avatar }); });
app.get("/identity", (req, res) => {
  const stack = (app._router || app.router).stack;
  res.json({ same: stack.some((l) => l.handle === cors) && stack.some((l) => l.handle === api) });
});
app.use((err, req, res, next) => res.status(500).json({ error: err.message }));
const server = app.listen(0, "127.0.0.1", () => console.log("port " + server.address().port));
`,
);
fs.writeFileSync(path.join(work, "orders.txt"), "");

// A fake glintd that keeps the events it receives.
const received = [];
const glintd = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    if (req.url === "/v1/events") {
      try {
        received.push(...JSON.parse(body));
      } catch {
        // ignore
      }
      res.writeHead(202).end("{}");
    } else {
      res.writeHead(404).end();
    }
  });
});
await new Promise((r) => glintd.listen(0, "127.0.0.1", r));
const glintUrl = `http://127.0.0.1:${glintd.address().port}`;

/** Starts the app, sends the paths, stops it; the answers by path. */
function run(project, paths, extra = {}) {
  const env = { ...process.env, GLINT_URL: glintUrl, GLINT_PROJECT: project, GLINT_ENABLED: "1", NODE_OPTIONS: shim, ...extra };
  delete env.GLINT_FRAMEWORKS;
  Object.assign(env, extra);
  for (const k of Object.keys(env)) if (env[k] === undefined) delete env[k];
  return new Promise((resolve) => {
    const child = spawn(process.execPath, ["app.mjs"], { cwd: work, env });
    let out = "";
    const answers = {};
    child.stderr.on("data", (d) => (out += d));
    child.stdout.on("data", async (d) => {
      out += d;
      const m = out.match(/port (\d+)/);
      if (!m || answers.started) return;
      answers.started = true;
      for (const p of paths) {
        try {
          const r = await new Promise((ok, fail) => http.get(`http://127.0.0.1:${m[1]}${p}`, (res) => {
            let b = "";
            res.on("data", (c) => (b += c));
            res.on("end", () => ok({ status: res.statusCode, body: b }));
          }).on("error", fail));
          answers[p] = r;
        } catch (e) {
          answers[p] = { status: 0, body: String(e) };
        }
      }
      setTimeout(() => child.kill(), 600);
    });
    child.on("exit", () => setTimeout(() => resolve({ answers, out }), 300));
    setTimeout(() => child.kill(), 20000);
  });
}

const of = (project) => received.filter((e) => e.project === project);
const rootOf = (evs, part) => evs.find((e) => e.kind === "core.measure" && !e.parent && String(e.payload.name).includes(part));
const kids = (evs, id) => evs.filter((e) => e.parent === id);
const phases = (evs, root) => (root ? kids(evs, root.id).filter((e) => e.kind === "core.measure").map((e) => e.payload.name) : []);

// ---- on
const on = await run("express-trace", ["/api/orders/ada", "/page", "/boom", "/identity"]);
const evs = of("express-trace");
const orders = rootOf(evs, "/api/orders/:customer");
const names = phases(evs, orders);
check(on.answers["/api/orders/ada"] && on.answers["/api/orders/ada"].body === '{"n":1}', "the app answers as before");
check(orders && names[0] === "middleware", `fast middleware fold into one "middleware" phase (${names.join(", ")})`);
check(names.includes("middleware session") && names.includes("middleware authenticate"), "a middleware that sent something or took a millisecond is a phase by its name");
check(!names.includes("middleware cors"), "a fast middleware that sent nothing is folded");
check(names.includes("route GET /api/orders/:customer") && names[names.length - 1] === "response", "the route (with its router's mount path) and the response are phases, in order");
const phaseId = (root, name) => (kids(evs, root.id).find((e) => e.kind === "core.measure" && e.payload.name === name) || {}).id;
const routeSql = evs.filter((e) => e.kind === "sql.query" && e.parent === phaseId(orders, "route GET /api/orders/:customer"));
check(routeSql.length === 2 && routeSql.every((e) => e.payload.component === "app"), `the route's queries (also after an await) are children of its phase, component app (${routeSql.length})`);
const sessionSql = evs.filter((e) => e.kind === "sql.query" && e.parent === phaseId(orders, "middleware session"));
check(sessionSql.length === 1 && sessionSql[0].payload.component === "package glint-test-session", "a package's query is a child of its middleware's phase, component package glint-test-session");
const comps = (orders && orders.payload.components) || [];
check(comps[0] && comps[0].name === "app" && comps[0].queries === 2 && comps.some((c) => c.name === "package glint-test-session" && c.queries === 1), `the root counts queries per component (${JSON.stringify(comps)})`);
const ph = kids(evs, orders.id).filter((e) => e.kind === "core.measure");
const sum = ph.reduce((a, e) => a + e.payload.duration_ms, 0);
check(sum <= orders.payload.duration_ms + 0.5 && sum > orders.payload.duration_ms * 0.5, `phases follow each other within the request (${sum.toFixed(2)} of ${orders.payload.duration_ms} ms)`);
const page = rootOf(evs, "/page");
check(phases(evs, page).includes("render orders"), `res.render is a phase (${phases(evs, page).join(", ")})`);
const boom = rootOf(evs, "/boom");
const exc = evs.find((e) => e.kind === "core.exception" && e.parent === phaseId(boom, "route GET /boom"));
check(exc && exc.payload.context && exc.payload.context.component === "app", "the route's exception is a child of its phase, component app");
check(phases(evs, boom).includes("error handler (anonymous)"), "the app's error handler is a phase");
check(boom && (boom.payload.components || []).some((c) => c.name === "app" && c.problems === 1), "the root counts the exception as the app's problem");
check(on.answers["/identity"] && on.answers["/identity"].body === '{"same":true}', "the app's middleware and routers keep their identity in the router stack");
check(evs.filter((e) => e.kind === "core.measure" && !e.parent).every((e) => !e.meta || e.meta.label === "Express"), "roots stay labelled Express");

// ---- GLINT_FRAMEWORKS=off: no phases (nothing from the integration)
const off = await run("express-off", ["/api/orders/ada"], { GLINT_FRAMEWORKS: "off" });
check(off.answers["/api/orders/ada"] && off.answers["/api/orders/ada"].body === '{"n":1}' && of("express-off").length === 0, "GLINT_FRAMEWORKS=off sends nothing, and the app answers");

// ---- production: nothing is sent at all
const prod = await run("express-prod", ["/api/orders/ada"], { NODE_ENV: "production", GLINT_ENABLED: undefined });
check(prod.answers["/api/orders/ada"] && prod.answers["/api/orders/ada"].body === '{"n":1}' && of("express-prod").length === 0, "in production nothing is sent, and the app answers");

glintd.close();
fs.rmSync(work, { recursive: true, force: true });
finish(null, on.out);

function finish(skip, out) {
  let failed = 0;
  for (const [ok, what] of results) {
    if (!ok) failed++;
    console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  }
  if (skip) console.log(skip);
  if (failed && out) console.log(JSON.stringify(String(out).slice(0, 2000)));
  process.exit(failed ? 1 : 0);
}
