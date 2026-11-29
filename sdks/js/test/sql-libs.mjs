// Runs Glint's SQL capture for better-sqlite3 and Prisma (sdks/js/src/frameworks.js) in child
// processes, with the Node shim, against a fake glintd that keeps what it receives. Checks what
// arrives: statements with bindings, rows, errors and the app line, nothing recorded twice, and the
// off switches. Skips (exit 0) when the packages are not installed.
//
//   node sdks/js/test/sql-libs.mjs                    # deps in examples/frameworks/prisma/node_modules
//   GLINT_SQL_DEPS=/path/with/node_modules node sdks/js/test/sql-libs.mjs
//
// The packages come from that folder (npm install there first); nothing is installed here.
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { spawnSync, spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const deps = process.env.GLINT_SQL_DEPS ? path.resolve(process.env.GLINT_SQL_DEPS) : path.join(root, "examples/frameworks/prisma");
const have = (name) => fs.existsSync(path.join(deps, "node_modules", name, "package.json"));
if (!have("better-sqlite3") || !have("@prisma/client") || !have("prisma")) {
  console.log(`skip: better-sqlite3, @prisma/client and prisma are not installed in ${deps}`);
  process.exit(0);
}

const results = [];
const check = (ok, what) => results.push([!!ok, what]);
const work = fs.mkdtempSync(path.join(os.tmpdir(), "glint-sql-"));
const dbUrl = `file:${path.join(work, "test.db")}`;

// The SDK layout `glint install` writes: global.mjs next to src/ (check.py does the same).
const sdk = path.join(work, "sdk");
fs.mkdirSync(sdk);
fs.symlinkSync(path.join(root, "sdks/js/src"), path.join(sdk, "src"));
fs.copyFileSync(path.join(root, "sdks/global/global.mjs"), path.join(sdk, "global.mjs"));
const shim = `--import=file://${path.join(sdk, "global.mjs")}`;

// The example app runs from the work folder, where the packages it imports resolve.
fs.copyFileSync(path.join(root, "examples/frameworks/prisma/app.mjs"), path.join(work, "app.mjs"));
fs.symlinkSync(path.join(deps, "node_modules"), path.join(work, "node_modules"));

// Prisma client and tables for the example's schema.
const env0 = { ...process.env, DATABASE_URL: dbUrl };
delete env0.NODE_OPTIONS;
const gen = spawnSync(path.join(deps, "node_modules/.bin/prisma"), ["generate"], { cwd: deps, env: env0, encoding: "utf8" });
const push = spawnSync(path.join(deps, "node_modules/.bin/prisma"), ["db", "push", "--skip-generate"], { cwd: deps, env: env0, encoding: "utf8" });
if (gen.status !== 0 || push.status !== 0) {
  console.log(`skip: prisma generate or db push failed\n${(gen.stderr || "") + (push.stderr || "")}`.slice(0, 2000));
  process.exit(0);
}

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

function run(project, extra) {
  const env = { ...env0, GLINT_URL: glintUrl, GLINT_PROJECT: project, GLINT_ENABLED: "1", NODE_OPTIONS: shim, DATABASE_URL: dbUrl, ...extra };
  for (const k of Object.keys(env)) if (env[k] === undefined) delete env[k];
  fs.rmSync(path.join(work, "test.db"), { force: true });
  spawnSync(path.join(deps, "node_modules/.bin/prisma"), ["db", "push", "--skip-generate"], { cwd: deps, env: { ...env0, DATABASE_URL: dbUrl }, encoding: "utf8" });
  return new Promise((resolve) => {
    const child = spawn(process.execPath, ["app.mjs"], { cwd: work, env });
    let out = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (out += d));
    child.on("exit", (code) => setTimeout(() => resolve({ code, out }), 400));
  });
}

const sqlOf = (project) => received.filter((e) => e.project === project && e.kind === "sql.query");
const at = (e) => String((e.origin && e.origin.file) || "");

// ---- on: both libraries recorded
const on = await run("sql-libs", {});
check(on.code === 0, `the app runs to the end (${on.code})`);
check(/sqlite: SQLITE_CONSTRAINT_UNIQUE/.test(on.out) && /prisma: P2002/.test(on.out), "the app's own errors are still thrown and caught as before");
const lite = sqlOf("sql-libs").filter((e) => e.payload.conn === "sqlite");
const prisma = sqlOf("sql-libs").filter((e) => e.payload.conn === "prisma");
const dup = lite.find((e) => e.payload.error && /UNIQUE/.test(e.payload.error));
check(lite.length >= 4, `better-sqlite3 statements arrive (${lite.length})`);
check(dup && JSON.stringify(dup.payload.bindings) === '["ada",1]' && (dup.meta || {}).level === "error", "a failing better-sqlite3 insert arrives with its bindings and the error, as an error");
check(lite.some((e) => e.payload.rows === 1 && e.payload.sql.startsWith("insert") && e.payload.bindings && e.payload.bindings[0] === "ada"), "run() reports changes as rows");
check(lite.filter((e) => at(e).endsWith("app.mjs")).length === lite.length, "every better-sqlite3 statement points at the app line");
check(prisma.length >= 6, `Prisma statements arrive (${prisma.length})`);
const failed = prisma.find((e) => e.payload.error && /P2002/.test(e.payload.error));
check(failed && /INSERT INTO/.test(failed.payload.sql) && (failed.meta || {}).level === "error", "a failing Prisma insert arrives with its SQL and the P2002 error");
const finds = prisma.filter((e) => /^SELECT .*FROM `main`\.`User`/.test(e.payload.sql) && JSON.stringify(e.payload.bindings).includes("ada@example.com"));
check(finds.length === 1, `a findMany is recorded once, not twice (${finds.length})`);
check(prisma.every((e) => at(e).endsWith("app.mjs") || /BEGIN|COMMIT/.test(e.payload.sql)), "Prisma statements point at the app line (transaction edges at the transaction call)");
check(prisma.some((e) => /^BEGIN/.test(e.payload.sql)) && prisma.some((e) => /^COMMIT/.test(e.payload.sql)), "the transaction's BEGIN and COMMIT are recorded");
check(!received.some((e) => e.project === "sql-libs" && e.kind === "core.exception"), "nothing crashed the app");

// ---- GLINT_FRAMEWORKS=off: no SQL from either library
const off = await run("sql-libs-off", { GLINT_FRAMEWORKS: "off" });
check(off.code === 0 && sqlOf("sql-libs-off").length === 0, "GLINT_FRAMEWORKS=off records no SQL, and the app still runs");

// ---- production: nothing is sent at all
const prod = await run("sql-libs-prod", { NODE_ENV: "production", GLINT_ENABLED: undefined });
check(prod.code === 0 && received.filter((e) => e.project === "sql-libs-prod").length === 0, "in production nothing is sent, and the app still runs");

glintd.close();
fs.rmSync(work, { recursive: true, force: true });
let failedCount = 0;
for (const [ok, what] of results) {
  if (!ok) failedCount++;
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
}
if (failedCount) {
  console.log(JSON.stringify(on.out.slice(0, 2000)));
  process.exitCode = 1;
}
process.exit();
