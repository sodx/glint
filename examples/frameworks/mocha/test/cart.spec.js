const assert = require("node:assert");
const { total, price } = require("../cart");

describe("cart", () => {
  it("adds up", () => {
    assert.strictEqual(total(["apple", "pear"]), 42);
  });
  it("prices an unknown item", () => {
    assert.strictEqual(price("plum"), "0.00");
  });
  it("prices a known item", () => {
    assert.strictEqual(price("apple"), "20.00");
  });
  it.skip("later", () => {});
});
