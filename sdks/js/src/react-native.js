// `import 'glint-sdk/react-native'` as the first line of index.js (or app/_layout.tsx with Expo
// Router): Glint for a React Native app in development, when metro.config.js cannot use
// withGlint(). In a release bundle __DEV__ is false, Metro drops this block and nothing of Glint
// is left. See react-native-core.js for what it reports and where it sends it.
/* global __DEV__ */
if (__DEV__) {
  try {
    const RN = require("react-native");
    let scriptURL;
    try {
      const sc = RN.NativeModules && RN.NativeModules.SourceCode;
      scriptURL = sc && (typeof sc.getConstants === "function" ? sc.getConstants().scriptURL : sc.scriptURL);
    } catch {
      // ignore
    }
    if (!scriptURL) {
      try {
        const tm = RN.TurboModuleRegistry && RN.TurboModuleRegistry.get("SourceCode");
        scriptURL = tm && tm.getConstants().scriptURL;
      } catch {
        // ignore
      }
    }
    require("./react-native-core.js").install(globalThis.GLINT_OPTIONS || {}, { Platform: RN.Platform, scriptURL });
  } catch {
    // never break the app
  }
}
