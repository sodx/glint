const { test, expect } = require("@playwright/test");

test.describe("cart", () => {
  test("adds up", () => {
    expect(1 + 1).toBe(2);
  });

  test("total is wrong", async () => {
    await test.step("compute the total", async () => {
      expect(41).toBe(42);
    });
  });

  test("flaky once", () => {
    // fails on its first try and passes on the retry: Glint counts it as flaky, not failed
    if (test.info().retry === 0) throw new Error("first try fails");
  });

  test.skip("not yet", () => {});
});
