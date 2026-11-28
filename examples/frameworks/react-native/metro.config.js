// The one line Glint needs: development bundles report to glintd, release bundles stay as they are.
const { getDefaultConfig } = require("expo/metro-config");
const { withGlint } = require("glint-sdk/metro");

module.exports = withGlint(getDefaultConfig(__dirname));
