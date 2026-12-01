// node sdks/browser/test/wrapper.mjs: the wrapper is silent without the browser script and
// forwards to it when it is there.
import assert from "node:assert/strict";

const { glint } = await import("../index.js");

// No window at all (SSR, tests).
assert.equal(glint.active(), false);
assert.equal(glint("x").label("y").red().ids.length, 0);
assert.equal(glint.measure("m", () => 42), 42);
assert.equal(await glint.measure("m", async () => 7), 7);
assert.equal(await glint.pause("p"), undefined);
glint.flush();

// A page with the script.
const seen = [];
const fake = (...v) => (seen.push(["value", ...v]), { ids: ["1"], label: () => "labelled" });
fake.log = (...a) => (seen.push(["log", ...a]), { ids: ["2"] });
fake.measure = (name, fn) => (seen.push(["measure", name]), fn());
fake.exception = () => {
  throw new Error("broken script");
};
globalThis.window = { glint: fake };
assert.equal(glint.active(), true);
assert.equal(glint(1, 2).label("a"), "labelled");
assert.deepEqual(glint.log("hi", { a: 1 }).ids, ["2"]);
assert.equal(glint.measure("t", () => 5), 5);
assert.equal(glint.exception(new Error("e")).ids.length, 0, "a throwing script never reaches the caller");
assert.equal(glint.table([]).ids.length, 0, "a method the script lacks is a no-op");
assert.deepEqual(seen, [["value", 1, 2], ["log", "hi", { a: 1 }], ["measure", "t"]]);
console.log("ok");
