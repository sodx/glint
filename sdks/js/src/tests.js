// Test runners, with no reporter, flag or config: the global shim (sdks/global/global.mjs) calls
// install() at startup, and when this process is a test runner Glint listens to what the runner
// already knows.
//
// - Every failing test is a core.exception labelled "test failed", with `payload.test`: the
//   test's name, the file and line of the failing assertion, expected and actual when the runner
//   compared two values, and the runner. The error and its stack are the exception's own.
// - The run ends with one root core.measure, "jest: 2 failed, 41 passed in 3.2 s", holding the
//   counts. Passing tests are not sent one by one.
//
// How each runner is reached:
// - jest: its TestScheduler gets one more reporter (alongside the project's own reporters).
// - vitest: the built-in reporters' onTestRunEnd (the default, verbose, dot, agent, json, junit
//   and tap reporters) also tells Glint.
// - mocha: the runner's fail, pass, pending and end events.
// - node --test: each test file runs in a child process that streams its results to the parent;
//   the child reads its own stream as it goes out.
// - Playwright Test: each worker sends its finished attempts to the runner process, which
//   counts failed, flaky (passed on a retry), passed and skipped tests and sends at exit.
// - Cypress: opt-in only (cypressEvents(on), one call in cypress.config): after:spec and after:run.
//
// Workers and the processes a test starts report into the runner's run (GLINT_RUN). Output, exit
// codes and timing of the runner stay as they were. GLINT_TESTS=off turns it off.

import glintDefault, { internal } from "./index.js";

const { config, emit, parseStack, encode, SDK_PATH } = internal;

const LABEL = "test failed";
const isOff = () => !config.enabled || /^(0|off|false|no)$/i.test(process.env.GLINT_TESTS || process.env.GLINT_FRAMEWORKS || "");
const ANSI = /\x1b\[[0-9;]*[A-Za-z]/g;
const strip = (s) => String(s == null ? "" : s).replace(ANSI, "");

/** The frame where it failed: the test file's own line, else the first frame of the project. */
function where(frames, testFile) {
  const own = frames.filter((f) => f.file && !f.vendor && !f.file.startsWith("node:") && !f.file.startsWith(SDK_PATH));
  return (testFile && own.find((f) => f.file === testFile)) || own[0] || null;
}

/** One failing test. Never throws. */
export function sendFailure({ runner, name, error, file, line, expected, actual, phase, extra }) {
  if (isOff()) return null;
  try {
    const e = error && typeof error === "object" ? error : { message: String(error == null ? "test failed" : error) };
    const stack = strip(e.stack || "");
    // mocha prints stacks with paths relative to the working folder: make them whole again
    const cwd = typeof process !== "undefined" && process.cwd ? process.cwd() : "";
    const frames = (Array.isArray(e.frames) ? e.frames : parseStack(stack)).map((f) =>
      f && f.file && cwd && !/^(\/|[A-Za-z]:[\\/]|node:|file:|https?:|<)/.test(f.file) ? { ...f, file: `${cwd}/${f.file.replace(/^\.\//, "")}` } : f,
    );
    let message = strip(e.message || "").trim();
    if (!message) message = (stack.split("\n").find((l) => l.trim()) || "test failed").trim();
    const p = { class: String(e.name || (e.constructor && e.constructor.name !== "Object" && e.constructor.name) || "Error"), message: message.slice(0, 4000), frames };
    const at = where(frames, file);
    const test = { name: String(name), runner };
    if (file) test.file = file;
    if (at && at.file === file && at.line) test.line = at.line;
    else if (line) test.line = line;
    if (phase) test.phase = phase;
    for (const [k, v] of Object.entries(extra || {})) if (v !== undefined && v !== null) test[k] = v;
    const exp = expected !== undefined ? expected : e.expected;
    const act = actual !== undefined ? actual : e.actual;
    if (exp !== undefined || act !== undefined) {
      test.expected = typeof exp === "string" ? strip(exp).slice(0, 2000) : encode(exp);
      test.actual = typeof act === "string" ? strip(act).slice(0, 2000) : encode(act);
    }
    p.test = test;
    const site = at ? { file: at.file, line: at.line, col: at.col, fn: at.fn } : file ? { file, line: test.line } : {};
    return emit("core.exception", p, { level: "error", label: LABEL }, undefined, site);
  } catch {
    return null;
  }
}

/** The run's one summary, sent last so that it names the run. Never throws. */
export function sendSummary(runner, counts, ms) {
  if (isOff()) return null;
  try {
    const parts = ["failed", "errors", "flaky", "passed", "skipped"].filter((k) => counts[k]).map((k) => `${counts[k]} ${k}`);
    const name = `${runner}: ${parts.join(", ") || "no tests"} in ${(ms / 1000).toFixed(1)} s`;
    const test = { runner };
    for (const [k, v] of Object.entries(counts)) test[k] = Number(v) || 0;
    // no error level: the failing tests are the failures, the summary is not one more
    return emit("core.measure", { name, duration_ms: Math.round(ms * 1000) / 1000, test }, undefined, undefined, {});
  } catch {
    return null;
  }
}

/** Workers and servers a test starts report into this process's run. */
function shareRun() {
  try {
    if (!process.env.GLINT_RUN) process.env.GLINT_RUN = internal.RUN;
  } catch {
    // ignore
  }
}

async function flush(glint) {
  try {
    await glint.flush(1500);
  } catch {
    // ignore
  }
}

// ---------------------------------------------------------------- jest

function jestReporter(glint) {
  let start = Date.now();
  return {
    onRunStart(results) {
      start = (results && results.startTime) || Date.now();
    },
    onTestFileResult(test, result) {
      try {
        const file = result.testFilePath || (test && test.path);
        if (result.testExecError) {
          sendFailure({ runner: "jest", name: `${file}`, error: result.testExecError, file, phase: "load" });
        }
        for (const t of result.testResults || []) {
          if (t.status !== "failed") continue;
          const detail = (t.failureDetails || [])[0];
          const text = strip((t.failureMessages || [])[0] || "");
          const err = detail && typeof detail === "object" && (detail.message || detail.stack) ? detail : { message: text.split("\n")[0], stack: text };
          const m = detail && detail.matcherResult;
          sendFailure({
            runner: "jest",
            name: t.fullName || [...(t.ancestorTitles || []), t.title].join(" "),
            error: { name: err.name, message: err.message || text.split("\n")[0], stack: err.stack || text },
            file,
            line: t.location && t.location.line,
            expected: m ? m.expected : undefined,
            actual: m ? m.actual : undefined,
          });
        }
      } catch {
        // never change the run
      }
    },
    async onRunComplete(_contexts, r) {
      try {
        sendSummary(
          "jest",
          {
            failed: r.numFailedTests,
            errors: r.numRuntimeErrorTestSuites,
            passed: r.numPassedTests,
            skipped: (r.numPendingTests || 0) + (r.numTodoTests || 0),
          },
          Date.now() - start,
        );
      } catch {
        // ignore
      }
      await flush(glint);
    },
    getLastError() {
      return undefined;
    },
  };
}

function patchJest(req, glint) {
  const core = req("@jest/core");
  const add = (scheduler) => {
    try {
      if (!Object.prototype.hasOwnProperty.call(scheduler, "__glintReporter")) {
        scheduler.__glintReporter = true;
        scheduler.addReporter(jestReporter(glint));
      }
    } catch {
      // ignore
    }
  };
  // Jest 30 ships @jest/core as one bundle: reach TestScheduler's prototype through an instance.
  // Its constructor only stores its arguments.
  const probe = core.createTestScheduler && core.createTestScheduler.length === 2 ? core.createTestScheduler({ reporters: [] }, {}) : null;
  if (probe && typeof probe.then === "function") {
    return probe
      .then((s) => {
        const proto = Object.getPrototypeOf(s);
        if (!proto || proto.__glint || typeof proto._setupReporters !== "function") return;
        proto.__glint = true;
        const setup = proto._setupReporters;
        proto._setupReporters = async function (...a) {
          const out = await setup.apply(this, a);
          add(this);
          return out;
        };
      })
      .catch(() => patchJestModule(req, add));
  }
  return patchJestModule(req, add);
}

// Jest 29 and older: build/TestScheduler.js exports createTestScheduler as a plain property.
function patchJestModule(req, add) {
  try {
    const mod = req("@jest/core/build/TestScheduler");
    const create = mod.createTestScheduler;
    if (typeof create !== "function" || create.__glint) return;
    const patched = async function (...a) {
      const s = await create.apply(this, a);
      add(s);
      return s;
    };
    patched.__glint = true;
    mod.createTestScheduler = patched;
  } catch {
    // a version we do not know: JUnit or `glint run` still work
  }
}

// ---------------------------------------------------------------- vitest

async function patchVitest(nodeUrl) {
  const v = await import(nodeUrl);
  const seen = new WeakSet();
  let start = Date.now();
  const onStart = () => {
    start = Date.now();
  };
  const onEnd = (modules, unhandled) => {
    if (!modules || seen.has(modules)) return;
    seen.add(modules);
    const counts = { failed: 0, errors: 0, passed: 0, skipped: 0 };
    try {
      for (const m of modules) {
        const file = m.moduleId;
        const errs = (m.errors && m.errors()) || [];
        for (const err of errs) {
          counts.errors++;
          sendFailure({ runner: "vitest", name: file, error: fromVitest(err), file, phase: "load" });
        }
        for (const t of m.children.allTests()) {
          const r = t.result();
          if (!r) continue;
          if (r.state === "passed") counts.passed++;
          else if (r.state === "skipped" || r.state === "pending") counts.skipped++;
          else if (r.state === "failed") {
            counts.failed++;
            const e = (r.errors || [])[0] || {};
            sendFailure({ runner: "vitest", name: t.fullName, error: fromVitest(e), file, line: t.location && t.location.line, expected: e.expected, actual: e.actual });
          }
        }
      }
      for (const e of unhandled || []) {
        counts.errors++;
        sendFailure({ runner: "vitest", name: "unhandled error", error: fromVitest(e) });
      }
    } catch {
      // ignore
    }
    sendSummary("vitest", counts, Date.now() - start);
  };
  const names = ["DefaultReporter", "VerboseReporter", "DotReporter", "AgentReporter", "MinimalReporter", "JsonReporter", "JUnitReporter", "TapReporter", "TapFlatReporter", "GithubActionsReporter"];
  for (const n of names) {
    const proto = v[n] && v[n].prototype;
    if (!proto || Object.prototype.hasOwnProperty.call(proto, "__glint")) continue;
    proto.__glint = true;
    const end = proto.onTestRunEnd;
    const begin = proto.onTestRunStart;
    proto.onTestRunStart = function (...a) {
      onStart();
      return begin ? begin.apply(this, a) : undefined;
    };
    if (typeof end === "function") {
      proto.onTestRunEnd = function (modules, unhandled, ...rest) {
        onEnd(modules, unhandled);
        const out = end.call(this, modules, unhandled, ...rest);
        return out && typeof out.then === "function" ? out.then((x) => flushThen(x)) : out;
      };
    }
  }
}

let glintRef = null;
async function flushThen(x) {
  if (glintRef) await flush(glintRef);
  return x;
}

function fromVitest(e) {
  const out = { name: e.name || "Error", message: e.message || String(e), stack: e.stack || "" };
  if (Array.isArray(e.stacks) && e.stacks.length) {
    out.frames = e.stacks.map((s) => ({ file: s.file, line: s.line, col: s.column, fn: s.method || undefined, vendor: /[\\/]node_modules[\\/]/.test(s.file) || undefined }));
  }
  return out;
}

// ---------------------------------------------------------------- mocha

async function patchMocha(req) {
  // mocha 11 and older are CommonJS, 12 is an ES module: import() loads either, the same instance
  const mod = await import(new URL(`file://${req.resolve("mocha/lib/runner.js")}`).href);
  const Runner = [mod && mod.Runner, mod && mod.default, mod].find((r) => typeof r === "function" && r.prototype && typeof r.prototype.run === "function");
  const proto = Runner && Runner.prototype;
  if (!proto || proto.__glint) return;
  proto.__glint = true;
  const emitOriginal = proto.emit;
  proto.emit = function (name, ...a) {
    try {
      observeMocha(this, name, a);
    } catch {
      // ignore
    }
    return emitOriginal.call(this, name, ...a);
  };
}

const mochaRuns = new WeakMap();
function observeMocha(runner, name, a) {
  let s = mochaRuns.get(runner);
  if (!s) {
    s = { start: Date.now(), counts: { failed: 0, errors: 0, passed: 0, skipped: 0 }, done: false };
    mochaRuns.set(runner, s);
  }
  if (name === "start") s.start = Date.now();
  else if (name === "pass") s.counts.passed++;
  else if (name === "pending") s.counts.skipped++;
  else if (name === "fail") {
    const [test, err] = a;
    const hook = test && test.type === "hook";
    if (hook) s.counts.errors++;
    else s.counts.failed++;
    const title = test && (typeof test.fullTitle === "function" ? test.fullTitle() : test.title);
    sendFailure({ runner: "mocha", name: title || "test", error: err, file: test && test.file, phase: hook ? "hook" : undefined });
  } else if (name === "end" && !s.done) {
    s.done = true;
    sendSummary("mocha", s.counts, Date.now() - s.start);
    try {
      glintRef && glintRef.flushSync(1500);
    } catch {
      // ignore
    }
  }
}

// ---------------------------------------------------------------- node --test

// A test file's child process writes v8-serialized events to stdout (header, 4-byte length,
// message); the parent reads them back. The same bytes, read here as they go out.
async function tapNodeTest() {
  const v8 = await import("node:v8");
  const { Buffer } = await import("node:buffer");
  const deserialize = v8.default ? v8.default.deserialize : v8.deserialize;
  const header = Buffer.from([0xff]);
  let buf = Buffer.alloc(0);
  const counts = { failed: 0, errors: 0, passed: 0, skipped: 0 };
  let file = null;
  let sent = false;
  const decodeError = (raw, depth = 0) => {
    try {
      if (!raw || depth > 4) return raw;
      if (raw instanceof Uint8Array) {
        if (raw[0] !== 0) return { message: String(raw) };
        const v = deserialize(Buffer.from(raw).subarray(1));
        const props = (v && v.properties) || {};
        const val = (k) => props[k] && props[k].value;
        const e = { name: val("name") || v.constructor, message: val("message"), stack: val("stack"), code: val("code"), expected: val("expected"), actual: val("actual") };
        const cause = val("cause");
        if (cause) e.cause = decodeError(cause, depth + 1);
        return e;
      }
      return raw;
    } catch {
      return { message: "test failed" };
    }
  };
  const onEvent = (ev) => {
    const d = ev.data || {};
    if (d.file) file = d.file;
    const leaf = d.details && d.details.type !== "suite";
    if (ev.type === "test:pass" && leaf) {
      if (d.skip || d.todo) counts.skipped++;
      else counts.passed++;
    } else if (ev.type === "test:fail" && leaf) {
      if (d.todo) {
        counts.skipped++;
        return;
      }
      counts.failed++;
      let err = decodeError(d.details && d.details.error) || {};
      // the runner wraps what the test threw (ERR_TEST_FAILURE); report that
      if (err.code === "ERR_TEST_FAILURE" && err.cause && typeof err.cause === "object") err = err.cause;
      sendFailure({ runner: "node:test", name: d.name, error: err, file: d.file, line: d.line });
    } else if (ev.type === "test:summary" && !sent && d.counts) {
      sent = true;
      const c = d.counts;
      const base = file ? file.split(/[\\/]/).pop() : "";
      sendSummary(base ? `node:test ${base}` : "node:test", { failed: c.failed || 0, errors: c.cancelled || 0, passed: c.passed || 0, skipped: (c.skipped || 0) + (c.todo || 0) }, d.duration_ms || 0);
      try {
        glintRef && glintRef.flushSync(1500);
      } catch {
        // ignore
      }
    }
  };
  const read = (chunk) => {
    buf = buf.length ? Buffer.concat([buf, chunk]) : Buffer.from(chunk);
    for (;;) {
      const at = buf.indexOf(header);
      if (at < 0) {
        buf = Buffer.alloc(0);
        return;
      }
      if (at > 0) buf = buf.subarray(at);
      if (buf.length < 6) return;
      const len = buf.readUInt32BE(2);
      if (len > 64 * 1024 * 1024) {
        buf = buf.subarray(1);
        continue;
      }
      if (buf.length < 6 + len) return;
      const body = buf.subarray(6, 6 + len);
      buf = buf.subarray(6 + len);
      let ev = null;
      try {
        ev = deserialize(body);
      } catch {
        continue;
      }
      if (ev && typeof ev.type === "string") onEvent(ev);
    }
  };
  const out = process.stdout;
  const write = out.write;
  out.write = function (chunk, ...a) {
    try {
      if (chunk instanceof Uint8Array) read(chunk);
    } catch {
      // ignore
    }
    return write.call(this, chunk, ...a);
  };
}

// ---------------------------------------------------------------- playwright

// Playwright runs each test in a worker process, and the runner process holds the final outcome.
// Only the worker knows the title path, file, line and retry (test.info() at testBegin), and the
// steps and their expected values. So each worker sends one extra IPC message per finished
// attempt, "__glint_test__", over the channel Playwright already uses; Playwright ignores
// messages it does not know. The runner listens to every worker it forks, decides per test (a
// test that failed and then passed is flaky, not failed), and at exit sends one failure per test
// that failed for good, and one summary.
const PW_MSG = "__glint_test__";
const PW_FAILED = new Set(["failed", "timedOut", "interrupted"]);

async function playwrightWorker() {
  const send = process.send;
  if (typeof send !== "function") return;
  const { createRequire } = (await import("node:module")).default;
  let pw = null;
  try {
    pw = createRequire(`${process.cwd()}/`)("@playwright/test");
  } catch {
    // the project loads Playwright another way: this worker reports nothing
  }
  if (!pw || !pw.test || typeof pw.test.info !== "function") return;
  const runs = new Map(); // testId -> { info, steps: Map<stepId, { title, category, expected, error, done }> }
  const observe = (m) => {
    const inner = m && m.method === "__dispatch__" ? m.params : null;
    if (!inner || typeof inner.method !== "string") return;
    const p = inner.params || {};
    if (inner.method === "testBegin") {
      let info = null;
      try {
        const ti = pw.test.info();
        info = { title: ti.titlePath.slice(1), file: ti.file, line: ti.line, project: ti.project && ti.project.name, retry: ti.retry };
      } catch {
        info = null;
      }
      runs.set(p.testId, { info, steps: new Map() });
    } else if (inner.method === "stepBegin") {
      const r = runs.get(p.testId);
      if (r) r.steps.set(p.stepId, { title: p.title, category: p.category, expected: p.params ? p.params.expected : undefined, done: false });
    } else if (inner.method === "stepEnd") {
      const s = runs.get(p.testId)?.steps.get(p.stepId);
      if (s) {
        s.done = true;
        s.error = p.error;
      }
    } else if (inner.method === "testEnd") {
      const r = runs.get(p.testId);
      runs.delete(p.testId);
      if (!r || !r.info) return;
      const steps = [...r.steps.values()];
      const failedExpect = steps.filter((s) => s.category === "expect" && (s.error || !s.done)).pop();
      const failedStep = steps.filter((s) => s.category === "test.step" && (s.error || !s.done)).pop();
      send.call(process, {
        method: PW_MSG,
        params: {
          testId: p.testId,
          status: p.status,
          expectedStatus: p.expectedStatus,
          duration: p.duration,
          errors: p.errors || [],
          ...r.info,
          step: failedStep ? failedStep.title : undefined,
          expected: failedExpect ? failedExpect.expected : undefined,
        },
      });
    }
  };
  process.send = function (m, ...rest) {
    try {
      observe(m);
    } catch {
      // never change the run
    }
    return send.call(this, m, ...rest);
  };
}

function playwrightRunner(glint, cp) {
  const attempts = new Map(); // testId -> attempts, in the order they ended
  const started = Date.now();
  let sent = false;
  if (!cp || typeof cp.fork !== "function") return;
  const fork = cp.fork;
  cp.fork = function (...a) {
    const child = fork.apply(this, a);
    try {
      child.on("message", (m) => {
        if (!m || m.method !== PW_MSG || !m.params) return;
        const list = attempts.get(m.params.testId) || [];
        list.push(m.params);
        attempts.set(m.params.testId, list);
      });
    } catch {
      // ignore
    }
    return child;
  };
  const finish = () => {
    if (sent || attempts.size === 0) return;
    sent = true;
    try {
      const counts = { failed: 0, flaky: 0, passed: 0, skipped: 0 };
      for (const list of attempts.values()) {
        const last = list[list.length - 1];
        const earlierFailed = list.slice(0, -1).some((a) => PW_FAILED.has(a.status));
        if (PW_FAILED.has(last.status)) {
          counts.failed++;
          const loc = (last.errors[0] && last.errors[0].location) || null;
          const e = last.errors[0] || {};
          sendFailure({
            runner: "playwright",
            name: (last.title || []).join(" › ") || last.testId,
            error: { name: "Error", message: e.message || `${last.status}`, stack: e.stack || "" },
            file: (loc && loc.file) || last.file,
            line: (loc && loc.line) || last.line,
            expected: last.expected,
            // the matcher's message ends "Received: <value>" (expect(received).toBe(expected))
            actual: last.expected !== undefined ? (/^Received: (.*)$/m.exec(strip(e.message || "")) || [])[1] : undefined,
            extra: { project: last.project, retry: last.retry, step: last.step, status: last.status },
          });
        } else if (last.status === "skipped") counts.skipped++;
        else if (earlierFailed) counts.flaky++;
        else counts.passed++;
      }
      sendSummary("playwright", counts, Date.now() - started);
    } catch {
      // never change the run
    }
    try {
      glint.flushSync(1500);
    } catch {
      // ignore
    }
  };
  process.on("exit", finish);
}

// ---------------------------------------------------------------- cypress

// Cypress runs its specs in a browser; the Node side (setupNodeEvents) runs in Cypress's server
// process, which the global shim does not reach. So Cypress is opt-in: one call in
// cypress.config.js, which reports the same events as the other runners.
//
//   async setupNodeEvents(on, config) {
//     const { cypressEvents } = await import(pathToFileURL(join(homedir(), ".glint/sdk/js/src/tests.js")).href);
//     cypressEvents(on);
//     return config;
//   }
//
// after:spec reports each failing test (title path, spec file, the error and the retry) and
// after:run sends the run's one summary. Passing tests are not sent.
export function cypressEvents(on) {
  if (isOff() || typeof on !== "function") return;
  const start = Date.now();
  const seen = { failed: 0, flaky: 0, passed: 0, skipped: 0 };
  on("after:spec", (spec, results) => {
    try {
      for (const t of (results && results.tests) || []) {
        const attempts = Array.isArray(t.attempts) ? t.attempts : [];
        if (t.state === "failed") {
          seen.failed++;
          const err = (attempts[attempts.length - 1] || {}).error || {};
          sendFailure({
            runner: "cypress",
            name: (Array.isArray(t.title) ? t.title : [String(t.title)]).join(" › "),
            error: { name: err.name || "Error", message: t.displayError || err.message || "test failed", stack: err.stack || "" },
            file: spec && (spec.absolute || spec.relative),
            extra: { spec: spec && spec.relative, retry: Math.max(0, attempts.length - 1) },
          });
        } else if (t.state === "passed") {
          if (attempts.some((a) => a.state === "failed")) seen.flaky++;
          else seen.passed++;
        } else seen.skipped++;
      }
    } catch {
      // never change the run
    }
  });
  on("after:run", (results) => {
    try {
      const r = results || {};
      sendSummary(
        "cypress",
        {
          failed: r.totalFailed ?? seen.failed,
          flaky: seen.flaky,
          passed: r.totalPassed ?? seen.passed,
          skipped: (r.totalSkipped || 0) + (r.totalPending || 0) || seen.skipped,
        },
        r.totalDuration ?? Date.now() - start,
      );
      glintDefault.flushSync(1500);
    } catch {
      // ignore
    }
  });
}

// ---------------------------------------------------------------- entry point

let installed = false;

/** Which runner this process is, from its main script. */
export function detect(argv = process.argv, env = process.env, realpath = (p) => p) {
  if (env.NODE_TEST_CONTEXT === "child-v8") return { runner: "node:test" };
  const main = argv[1] ? realpath(argv[1]).replace(/\\/g, "/") : "";
  if (/\/jest(-cli)?\/bin\/jest(\.js)?$/.test(main)) return { runner: "jest", main };
  if (/\/vitest\/vitest\.mjs$/.test(main)) return { runner: "vitest", main };
  if (/\/mocha\/(bin\/(_?mocha|mocha\.js)|lib\/cli\/cli\.js)$/.test(main)) return { runner: "mocha", main };
  if (/\/(@playwright\/test|playwright)\/cli\.js$/.test(main)) return { runner: "playwright", main };
  if (/\/playwright\/lib\/worker\/workerProcessEntry\.js$/.test(main) && env.PLAYWRIGHT_TEST) return { runner: "playwright:worker", main };
  return null;
}

export async function install(glint) {
  if (installed || typeof process === "undefined" || isOff()) return;
  installed = true;
  glintRef = glint;
  try {
    const fs = await import("node:fs");
    const found = detect(process.argv, process.env, (p) => {
      try {
        return fs.realpathSync(p);
      } catch {
        return p;
      }
    });
    if (!found) return;
    if (found.runner === "node:test") return await tapNodeTest();
    if (found.runner === "playwright:worker") return await playwrightWorker();
    shareRun();
    const { createRequire } = (await import("node:module")).default;
    const req = createRequire(found.main);
    if (found.runner === "playwright") return playwrightRunner(glint, (await import("node:child_process")).default);
    if (found.runner === "jest") await patchJest(req, glint);
    else if (found.runner === "vitest") await patchVitest(new URL(`file://${req.resolve("vitest/node")}`).href);
    else if (found.runner === "mocha") await patchMocha(req);
  } catch {
    // a version we do not know: the run goes on as before
  }
}
