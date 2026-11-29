// Checks the test-runner capture (src/tests.js) without any runner installed: which process is
// which runner (detect), and what the Cypress opt-in sends for a fake run. A fake glintd in this
// process receives the events. Exit 1 on failure.
//
//   node sdks/js/test/tests.mjs
//
// The real runners are checked end to end by examples/frameworks/check.py (playwright, jest,
// vitest, mocha, node --test), which skips a runner whose package cannot be installed.
import http from "node:http";

const results = [];
const check = (ok, what) => results.push([!!ok, what]);

const received = [];
const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    if (req.url === "/v1/events") {
      received.push(...JSON.parse(body));
      res.writeHead(202).end("{}");
    } else {
      res.writeHead(404).end();
    }
  });
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
process.env.GLINT_URL = `http://127.0.0.1:${server.address().port}`;
process.env.GLINT_ENABLED = "1";
process.env.GLINT_PROJECT = "sdk-tests";
delete process.env.GLINT_TESTS;
delete process.env.GLINT_FRAMEWORKS;

const { detect, cypressEvents } = await import("../src/tests.js");

// ---- which process is which runner
const pwCli = "/x/node_modules/@playwright/test/cli.js";
check(detect([null, pwCli], {}, (p) => p)?.runner === "playwright", "playwright's cli is the playwright runner");
check(detect([null, "/x/node_modules/playwright/cli.js"], {}, (p) => p)?.runner === "playwright", "the playwright package's cli is the runner too");
const worker = "/x/node_modules/playwright/lib/worker/workerProcessEntry.js";
check(detect([null, worker], { PLAYWRIGHT_TEST: "1" }, (p) => p)?.runner === "playwright:worker", "a playwright worker is recognised when PLAYWRIGHT_TEST is set");
check(detect([null, worker], {}, (p) => p) === null, "a worker without PLAYWRIGHT_TEST is not a test runner");
check(detect([null, "/x/app/server.js"], {}, (p) => p) === null, "an ordinary program is not a test runner");
check(detect([null, "/x/node_modules/jest/bin/jest.js"], {}, (p) => p)?.runner === "jest", "jest is still detected");

// ---- the Cypress opt-in: one failure (with its retry), one flaky, one skipped, one summary
const handlers = {};
cypressEvents((name, fn) => {
  handlers[name] = fn;
});
check(typeof handlers["after:spec"] === "function" && typeof handlers["after:run"] === "function", "cypressEvents registers after:spec and after:run");
handlers["after:spec"](
  { relative: "cypress/e2e/cart.cy.js", absolute: "/x/cypress/e2e/cart.cy.js" },
  {
    tests: [
      { title: ["cart", "adds up"], state: "failed", displayError: "expected 41 to equal 42", attempts: [{ state: "failed", error: { name: "AssertionError", message: "expected 41 to equal 42", stack: "" } }] },
      { title: ["cart", "flaky"], state: "passed", attempts: [{ state: "failed", error: { message: "boom" } }, { state: "passed" }] },
      { title: ["cart", "later"], state: "pending", attempts: [] },
      { title: ["cart", "fine"], state: "passed", attempts: [{ state: "passed" }] },
    ],
  },
);
handlers["after:run"]({ totalFailed: 1, totalPassed: 1, totalPending: 1, totalSkipped: 0, totalDuration: 1234 });

await new Promise((resolve) => setTimeout(resolve, 300));
const fails = received.filter((e) => e.kind === "core.exception" && e.payload && e.payload.test && e.payload.test.runner === "cypress");
const sums = received.filter((e) => e.kind === "core.measure" && e.payload && e.payload.test && e.payload.test.runner === "cypress");
check(fails.length === 1, `one failure is sent, not the passing tests (${fails.length})`);
check(fails[0] && fails[0].payload.test.name === "cart › adds up", "the failure carries its title path");
check(fails[0] && fails[0].payload.test.spec === "cypress/e2e/cart.cy.js", "and the spec file");
check(sums.length === 1 && sums[0].payload.test.failed === 1 && sums[0].payload.test.flaky === 1 && sums[0].payload.test.skipped === 1 && sums[0].payload.test.passed === 1, `one summary with the counts (${sums.length})`);

server.close();
const failed = results.filter(([ok]) => !ok);
for (const [ok, what] of results) console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
process.exit(failed.length ? 1 : 0);
