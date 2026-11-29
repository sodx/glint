// No browser is opened: the checks are plain expect() assertions. One test retries, so one is flaky.
const { defineConfig } = require("@playwright/test");

module.exports = defineConfig({
  retries: 1,
  workers: 2,
  reporter: "list",
  projects: [{ name: "plain" }],
});
