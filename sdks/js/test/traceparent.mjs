// node sdks/js/test/traceparent.mjs: a W3C traceparent header gives its trace id (PROTOCOL.md §7.4).
import assert from "node:assert/strict";
import { traceOf } from "../src/frameworks.js";

const t = "4bf92f3577b34da6a3ce929d0e0e4736";
assert.equal(traceOf(`00-${t}-00f067aa0ba902b7-01`), t);
assert.equal(traceOf(` 00-${t.toUpperCase()}-00f067aa0ba902b7-00 `), t);
for (const bad of [`00-${"0".repeat(32)}-00f067aa0ba902b7-01`, `00-${t}-00f067aa0ba902b7`, "nonsense", undefined, 7]) {
  assert.equal(traceOf(bad), null, String(bad));
}
console.log("ok");
