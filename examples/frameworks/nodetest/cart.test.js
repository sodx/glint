const test = require("node:test");
const assert = require("node:assert");
const { total, price } = require("./cart");

test("adds up", () => {
  assert.strictEqual(total(["apple", "pear"]), 42);
});
test("prices an unknown item", () => {
  assert.strictEqual(price("plum"), "0.00");
});
test("prices a known item", () => {
  assert.strictEqual(price("apple"), "20.00");
});
test("later", { skip: true }, () => {});
