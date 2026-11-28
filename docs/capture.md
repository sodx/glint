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

`sdks/js/src/vite.js` is a Vite plugin that puts the browser script on dev server pages and nothing
in a production build. `examples/frameworks/` holds a small app for each framework (Electron and electron-vite included), and
`python3 examples/frameworks/check.py` runs the ones whose toolchain is installed against a sandbox
glintd and checks what arrives.

[Back to the README](../README.md)
