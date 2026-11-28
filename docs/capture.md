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

## Where an event comes from

Every event names the line of your code it came from (`origin.file`, `line`, `fn`). The SDKs skip
their own frames and, for requests, SQL and logs, the frames of libraries and of Node itself. Apps
often wrap `fetch`, `http.request` or a logger in a function that only passes its arguments on: a
request ledger, a retry or auth helper, a test double. That wrapper is not where a request comes
from, so the Node SDK skips a frame whose line hands its arguments to another function
(`real.apply(this, args)`, `.call(this, …)`, `Reflect.apply(…)`, `fn(...args)`) and takes the
caller instead. Requests and logs also keep the next five callers in `origin.stack`, so a call that
passes through several modules stays traceable.

A wrapper the heuristic misses can be named: `GLINT_ORIGIN_SKIP=ledgered,withRetry` skips frames of
functions with those names (a method matches by its own name too). The browser script cannot read
source lines, so there only names count: `data-origin-skip="ledgered"` on its tag, or
`window.GLINT_ORIGIN_SKIP`; in an Electron app the main process passes `GLINT_ORIGIN_SKIP` on to the
renderers. The browser script also skips library frames above the page's own code, and takes a
request's line when the request starts.

## Electron

An Electron app in development reports like any Node program and its pages like a dev web page,
with nothing added to the app. Electron honours `NODE_OPTIONS` while it runs unpackaged, so the
Node shim loads into `electron .`, `npm start`, electron-forge and `electron-vite dev`, and from
the main process it reaches the rest:

| Process | What arrives |
| --- | --- |
| Main | `glint()`, uncaught errors with the failing frame's values, unhandled promise rejections (Electron only prints those), renderers and helpers that crash |
| Renderers | what the browser script reports: uncaught errors, `console.error`, failed requests, `window.glint()` |
| Utility processes (`utilityProcess.fork`) | `glint()` and uncaught errors with values |

Each process is a run of its own, named `Electron main`, `Electron renderer: index.html` (or the
dev server address) and `Electron utility: worker.js`, and every event names its process in
`origin.thread`. Renderers get the browser script from a preload Glint adds to every session. It
works with context isolation and sandboxed renderers, and a page's Content-Security-Policy does not
block it, because the page sends its events to the main process over IPC rather than to glintd.
Only the app's own pages get it (files, custom schemes such as `app://`, and local dev servers),
never a website a window opens.

A packaged app ignores `NODE_OPTIONS` (and its `nodeOptions` fuse can forbid it), and the shim also
checks `app.isPackaged`, so nothing of this runs in a build you ship. `GLINT_ELECTRON=off` turns it
off in development too.

### Running it hidden with glint run

`glint run` starts a program, stops it, and says what failed while it ran. It is meant for coding
agents, which need to start an Electron app without it opening windows over your work:

```bash
glint run --timeout 20 -- npm start
glint run --timeout 30 -- npx electron-vite dev
```

- The app's windows are created hidden and never shown or focused, it stays out of the Dock, an
  uncaught main-process error goes to stderr instead of a dialog box, and its `userData` is a
  temporary folder, so it runs next to your own copy of the app. `--show` leaves windows alone.
- At the time limit, on Ctrl-C, or when the program exits, Glint stops what it started: SIGTERM to
  the program first, then to its process group and the processes below it, then SIGKILL. Nothing
  else on the machine is touched.
- Then a short summary on stderr: the failures recorded from those processes, one line per
  problem with its process and line. The exit status is the program's own when it failed, else 1
  when a failure was recorded, else 0.

`glint run` works for any command and needs no `glint install`: it gives the command Glint in PHP,
Python and Node from the copy of the SDKs inside `glint` (see "Try it on one project first" in
[INSTALL.md](INSTALL.md)). Hidden
pages still run their scripts, though a hidden window does not paint, so `requestAnimationFrame`
may not fire.

## Examples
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
in a production build. `examples/frameworks/` holds a small app for each framework (Electron and electron-vite included), and
`python3 examples/frameworks/check.py` runs the ones whose toolchain is installed against a sandbox
glintd and checks what arrives.

[Back to the README](../README.md)
