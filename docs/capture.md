# Errors and frameworks with no code

## Uncaught errors

The global install chains each language's own handlers, so uncaught errors of PHP, Python and
Node processes reach Glint while output and exit codes stay as they were. A web front end in
development gets the same with one tag, which also reports `console.error`, failed requests and
markers sent with `window.glint()`:

```html
<script src="http://127.0.0.1:23600/v1/browser.js" data-project="shop"></script>
```

## Frameworks

Laravel, Django, Flask, FastAPI, Express, Next.js and WordPress need no package, middleware or
settings: the global install hooks into them when they load. Each request becomes a run with one
summary at its root (method, route, controller or view, status, time, memory, number of queries),
and under it every SQL query with the line in your code that ran it, the framework's exceptions
with their request, log records, and outgoing HTTP calls that failed.

| Framework | Hooked through | SQL from |
| --- | --- | --- |
| Laravel (also `artisan serve` and queue workers, one run per job) | the PHP prepend file, as the app boots | every connection (`DB::listen`) |
| Django | the Python shim, when the request handler loads | every connection (`execute_wrapper`) |
| Flask, FastAPI, Starlette | the Python shim | SQLAlchemy |
| Express, Next.js, any `node:http` server | the Node shim (`NODE_OPTIONS`) | `pg`, `mysql2`, `node:sqlite` |
| WordPress, Gutenberg included | the PHP prepend file, before WordPress loads | `$wpdb`, with the theme or plugin line behind each query |

WordPress also reports database errors, `WP_Error`s, `_doing_it_wrong()` and deprecation notices,
mail sent with `wp_mail()`, HTTP API calls and REST responses with an error status. The browser
script goes into the front end, wp-admin and the login page, and in the block editor invalid blocks
and notices such as "Updating failed" arrive with the reason. `Glint\WordPress` adds `post()`,
`user()`, `query()`, `hooks('save_post')`, `template()`, `conditionals()`, `options()` and
`queries()` for code. A production site is left alone, and `GLINT_WP` chooses what to report.

## React Native and Expo

An app in development reports uncaught errors, unhandled promise rejections, `console.error` and
`console.warn`, failed `fetch` and XHR requests, and `glint()` markers. Metro maps each stack back
to your source files, and every event names the platform and device, such as
`iOS 18.2 simulator (iPhone)` or `Android 15 emulator (sdk_gphone64_arm64)`. Metro itself sends
the errors behind the red box: syntax errors and imports that do not resolve, with file and line.

Install the JavaScript SDK into the app and add one line to `metro.config.js`:

```bash
npm install --save-dev ~/.glint/sdk/js
```

```js
// metro.config.js
const { getDefaultConfig } = require("expo/metro-config"); // bare React Native: @react-native/metro-config
const { withGlint } = require("glint-sdk/metro");

module.exports = withGlint(getDefaultConfig(__dirname));
```

Restart Metro (`npx expo start`, or `npx react-native start`) and reload the app. `withGlint()`
appends Glint's module to React Native's `InitializeCore` in development bundles, so it runs before
your `index.js` and sees errors from the first line. Release bundles are built exactly as before.
When `metro.config.js` cannot change, put `import "glint-sdk/react-native";` on the first line of
`index.js` (with Expo Router, of `app/_layout.tsx`); a release build drops it too. Options:
`withGlint(config, { project, url, deviceUrl, adbReverse })`. In TypeScript, add `"glint-sdk/react-native"` to
`compilerOptions.types` for the global `glint()`. In a release bundle `glint` is not defined, so
markers that may ship belong behind `if (__DEV__)`.

The app sends events to glintd the way it reached Metro. glintd itself stays on 127.0.0.1:

| Where the app runs | How it reaches glintd | What you do |
| --- | --- | --- |
| iOS simulator | `127.0.0.1:23600`: the simulator shares the Mac's network | nothing |
| Android emulator | `10.0.2.2:23600`, the emulator's name for the Mac's loopback | nothing |
| Android phone on USB | `127.0.0.1:23600` through `adb reverse tcp:23600 tcp:23600` | nothing: Metro runs it at start for attached devices; run it yourself for a phone plugged in later |
| iPhone, or Android phone without USB | the Mac's LAN address, through the phones listener | `glint devices on`, and `glint devices off` when done |

An iPhone always needs the phones listener, since iOS has nothing like `adb reverse`. Prefer USB
and `adb reverse` for Android phones: nothing listens beyond the Mac then.

`glint devices on` (or Settings, Phones on Wi-Fi, in the window) starts a second listener on every
network of this Mac, port 23601, with a new random token. It takes events only, each request with
that token and `X-Glint: 1`; it cannot be used to read events, settings or files. The app asks Metro
for the port and token, so it needs no restart. It runs until `glint devices off`, Turn off in the
window, or glintd stops; while it runs, the window shows a line about it and `glint doctor` names
it. macOS may ask whether glintd may accept incoming connections.

The trade-off: Metro gives the token to whatever asks it, and Metro on the same Wi-Fi already
serves your app's source code to anyone who can reach it. While the listener is on, assume anyone
on that network can add events to your Glint, and your coding agents read those events. Turn it on
for a session on a network you trust, and off afterwards. docs/PROTOCOL.md §1.1 has the details.

Hermes cannot read the local variables of its own frames, so React Native exceptions arrive
without frame values. Put `glint(value)` where you need one. `examples/frameworks/react-native`
is an Expo app with a button for each case. To try it on a simulator: `npm install` there, start
glintd, run `npx expo start`, press `i` (iOS simulator) or `a` (Android emulator), tap the buttons,
and look at the run named after the device in Glint.

`sdks/js/src/vite.js` is a Vite plugin that puts the browser script on dev server pages and nothing
in a production build. `examples/frameworks/` holds a small app for each framework, and
`python3 examples/frameworks/check.py` runs the ones whose toolchain is installed against a sandbox
glintd and checks what arrives.

[Back to the README](../README.md)
