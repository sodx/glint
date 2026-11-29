// Runs a program whose failing frame holds better-sqlite3 objects (a native addon) under the Node
// shim, and checks that reading those values never kills it: V8 calls an addon's native getters to
// preview an object, and one that throws there, while the program is paused in a throw, aborts the
// process from C++ (src/locals.js). Skips (exit 0) when better-sqlite3 is not installed.
//
//   node sdks/js/test/native-locals.mjs               # deps in examples/frameworks/prisma/node_modules
//   GLINT_SQL_DEPS=/path/with/node_modules node sdks/js/test/native-locals.mjs
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../../..");
const deps = process.env.GLINT_SQL_DEPS ? path.resolve(process.env.GLINT_SQL_DEPS) : path.join(root, "examples/frameworks/prisma");
if (!fs.existsSync(path.join(deps, "node_modules/better-sqlite3/package.json"))) {
  console.log(`skip: better-sqlite3 is not installed in ${deps}`);
  process.exit(0);
}

const work = fs.mkdtempSync(path.join(os.tmpdir(), "glint-native-locals-"));
const sdk = path.join(work, "sdk");
fs.mkdirSync(sdk);
// Copied, not linked, as `glint install` does: the SDK's own frames must sit under the shim's folder.
fs.cpSync(path.join(root, "sdks/js/src"), path.join(sdk, "src"), { recursive: true });
fs.copyFileSync(path.join(root, "sdks/global/global.mjs"), path.join(sdk, "global.mjs"));
fs.symlinkSync(path.join(deps, "node_modules"), path.join(work, "node_modules"));
// The statement is still iterating, so all() throws from native code, with the database, its
// statements and an iterator among the frame's values; then the same values in an uncaught crash.
fs.writeFileSync(
  path.join(work, "app.mjs"),
  `import Database from "better-sqlite3";
class Repo { constructor(db) { this.db = db; this.table = "users"; } }
function list(db) {
  const insert = db.prepare("insert into users (name) values (?)");
  insert.run("ada");
  const select = db.prepare("select * from users");
  const rows = select.iterate();
  const byName = new Map([["main", db], ["select", select]]);
  const repo = new Repo(db);
  return select.all();
}
const db = new Database(":memory:");
db.exec("create table users (id integer primary key, name text)");
try {
  list(db);
} catch (e) {
  console.log(JSON.stringify(e[Symbol.for("glint.vars")]?.[0]?.vars ?? null));
}
function crash(db, stmt) { const more = [db, stmt]; return stmt.nope(); }
crash(db, db.prepare("select 1"));
`,
);

const server = http.createServer((req, res) => {
  req.resume();
  req.on("end", () => res.end("{}"));
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const env = { ...process.env, NODE_OPTIONS: "", GLINT_URL: `http://127.0.0.1:${server.address().port}`, GLINT_PROJECT: "native-locals" };
delete env.GLINT_ENABLED;
delete env.GLINT_LOCALS;
const child = spawn(process.execPath, [`--import=file://${path.join(sdk, "global.mjs")}`, "app.mjs"], { cwd: work, env });
let out = "";
let err = "";
child.stdout.on("data", (d) => (out += d));
child.stderr.on("data", (d) => (err += d));
const [code, signal] = await new Promise((r) => child.on("close", (c, s) => r([c, s])));
server.close();
fs.rmSync(work, { recursive: true, force: true });

const results = [];
const check = (ok, what) => results.push([!!ok, what]);
let vars = null;
try {
  vars = JSON.parse(out.trim().split("\n")[0]);
} catch {
  // checked below
}
check(code === 1 && !signal && !/FATAL ERROR|napi/.test(err), `the program dies of its own error, not an abort (code ${code}, signal ${signal})`);
check(/stmt\.nope is not a function/.test(err), "the uncaught TypeError is the program's own");
check(vars && /^Database\b/.test(vars.db || "") && vars.select === "Statement", `the native objects are there by class name (${JSON.stringify(vars)})`);
check(vars && vars.repo === 'Repo {db: Database, table: "users"}', "a class instance holding one keeps its fields");
for (const [ok, what] of results) console.log(`${ok ? "ok" : "FAIL"} ${what}`);
if (results.some(([ok]) => !ok)) {
  console.log(err.slice(0, 2000));
  process.exit(1);
}
