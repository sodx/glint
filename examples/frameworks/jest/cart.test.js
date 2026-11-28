const { total, price, nightlyJob } = require("./cart");

describe("cart", () => {
  test("adds up", () => {
    expect(total(["apple", "pear"])).toBe(42);
  });
  test("prices an unknown item", () => {
    expect(price("plum")).toBe("0.00");
  });
  test("prices a known item", () => {
    expect(price("apple")).toBe("20.00");
  });
  test.skip("later", () => {});
  test("the job logs and goes on", () => {
    expect(nightlyJob()).toBe("done");
  });
});
