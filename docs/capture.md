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
`withGlint(config, { project, url, deviceUrl, lanPort, adbReverse })`. In TypeScript, add `"glint-sdk/react-native"` to
`compilerOptions.types` for the global `glint()`. In a release bundle `glint` is not defined, so
markers that may ship belong behind `if (__DEV__)`.

The app sends events to glintd the way it reached Metro:

| Where the app runs | How it reaches glintd | What you do |
| --- | --- | --- |
| iOS simulator | `127.0.0.1:23600`, the Mac's own network | nothing |
| Android emulator | `10.0.2.2:23600`, the emulator's name for the Mac | nothing |
| Android phone on USB | `127.0.0.1:23600` through `adb reverse tcp:23600 tcp:23600` | nothing: Metro runs it at start for attached devices; run it yourself for a phone plugged in later |
| iPhone or Android phone on Wi-Fi | the Mac's LAN address, port 23601 | turn on glintd's events-only listener (below) |

A phone on Wi-Fi needs glintd to listen beyond this Mac. Set `remote_addr = "0.0.0.0:23601"` in
`~/.glint/config.toml` (or `GLINT_REMOTE_ADDR`), restart glintd, then Metro; macOS may ask whether
glintd may accept incoming connections. That listener only takes events: it refuses every read,
setting and file request, and the main port stays on 127.0.0.1. The trade-off is that anyone on the
same network can then send events into your Glint, and your coding agents read those events, so
turn it on for the session and set it back to `off` afterwards, prefer a network you trust, and
use USB with `adb reverse` for Android phones, which needs no listener at all. Metro on the same
network already serves your app's source code to anyone who asks, so treat both the same way.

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
