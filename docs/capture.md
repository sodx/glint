# Errors and frameworks with no code

## Uncaught errors

The global install chains each language's own handlers, so uncaught errors of PHP, Python and
Node processes reach Glint while output and exit codes stay as they were. A web front end in
development gets the same with one tag, which also reports `console.error`, failed requests and
markers sent with `window.glint()`:

```html
<script src="http://127.0.0.1:23600/v1/browser.js" data-project="shop"></script>
```

Pages on `localhost`, `127.0.0.1`, `*.localhost` and `*.test` may send. A dev site with its own name
(DDEV `*.ddev.site`, Lando `*.lndo.site`, `site.local`, a company's local domain) goes in
`browser_origins`, in Settings or `~/.glint/config.toml`:

```toml
browser_origins = ["*.ddev.site", "https://*.local.example.com"]
```

Without it glintd answers `403` and the script says so once in the console.

The script also sends a W3C `traceparent` header with the page's own fetch and XHR calls, so the
PHP, Python or Node request each call starts shows in the window as coming from that page, and the
page lists its requests (PROTOCOL.md §7.4). For an API on another origin, list it:
`data-trace-origins="https://api.shop.test"` (that API must then allow the header in CORS).

### The Chrome extension

In Chrome, Glint's extension does the same with no tag and no
`browser_origins` entry: turn a site on in its popup and every page of that site gets the script,
its events go through the extension (`extension_origins`, which allows Glint's extension by
default), and its fetch and XHR calls carry the page's `traceparent`, also to APIs on other
origins and with no CORS change (one more switch in the popup asks Chrome for that access). The
popup says whether glintd is running, shows the tab's last failure and opens the page's run.
Pages the extension carries also send console.log, info and debug and every request that worked
(`data-capture="all"`, at most 100 per 5 s; a switch in the popup's Settings turns it off per site),
so a page's run reads like the browser's console and network panel; the tag sends only warnings,
errors and failed requests unless it carries `data-capture="all"` too.
The tag is still the way for Safari, Firefox, Playwright and CI, and for teammates without the
extension (ADR 0009).

Glint.app (at start), `glint install` and `glint extension` keep a copy in `~/.glint/extension`,
replaced when a newer Glint brings a newer one. Load it once: `chrome://extensions`, Developer
mode, Load unpacked, pick that folder (⌘⇧G in the picker, then paste the path: `~/.glint` is
hidden). After an update, press reload on Glint there. Settings → Browser pages → Chrome extension
shows the path, with Show the folder and Copy path; `glint doctor` says whether it is current.

### glint() in bundled code

`window.glint` exists only where the browser script runs, so a bare `glint(...)` in a webpack or
Vite bundle throws `ReferenceError` in staging and production. `sdks/browser` (package
`glint-browser`, not on npm yet: `npm i -D /path/to/glint/sdks/browser`, or copy its `index.js`
and `index.d.ts`) forwards each call to the script when the page has it and does nothing
otherwise, with TypeScript types for `glint`, `glint.log`, `glint.measure` and the rest:

```ts
import { glint } from "glint-browser";
glint(order).label("order");
const rows = await glint.measure("load rows", () => api.rows());
```

To use it as a global with no imports, let the bundler add the import where `glint` is used:

```js
// webpack.config.js
new webpack.ProvidePlugin({ glint: ["glint-browser", "glint"] });
```

```js
// vite.config.js, with unplugin-auto-import
AutoImport({ imports: [{ "glint-browser": ["glint"] }] });
```

```ts
// global.d.ts, for TypeScript
declare const glint: import("glint-browser").Glint;
```

## Frameworks

Laravel, Symfony, Django, Flask, FastAPI, Express, Next.js and WordPress need no package,
middleware or settings: the global install hooks into them when they load. Each request becomes a run with one
summary at its root (method, route, controller or view, status, time, memory, number of queries),
and under it every SQL query with the line in your code that ran it, the framework's exceptions
with their request, log records, and outgoing HTTP calls that failed.

| Framework | Hooked through | SQL from |
| --- | --- | --- |
| Laravel (also `artisan serve` and queue workers, one run per job) | the PHP prepend file, as the app boots | every connection (`DB::listen`) |
| Symfony 5.3+ (also `bin/console` and `messenger:consume`, one run per message) | the PHP prepend file names Glint's copy of the default `SymfonyRuntime`, which hands it the kernel | Doctrine DBAL 3.2+ and 4 (a driver middleware) |
| Django | the Python shim, when the request handler loads | every connection (`execute_wrapper`) |
| Flask, FastAPI, Starlette | the Python shim | SQLAlchemy |
| Celery, RQ workers (one run per task or job, no request) | the Python shim: Celery's task signals, RQ's `Job.perform` | Django, SQLAlchemy |
| Express, Next.js, any `node:http` server | the Node shim (`NODE_OPTIONS`) | `pg`, `mysql2`, `node:sqlite`, `better-sqlite3`, Prisma |
| WordPress, Gutenberg included | the PHP prepend file, before WordPress loads | `$wpdb`, with the theme or plugin line behind each query |

WordPress also reports database errors, `WP_Error`s, `_doing_it_wrong()` and deprecation notices,
mail sent with `wp_mail()`, HTTP API calls and REST responses with an error status. The browser
script goes into the front end, wp-admin and the login page, and in the block editor invalid blocks
and notices such as "Updating failed" arrive with the reason. Each request is also a call tree of
its phases (core, plugins, theme setup, init, the main query, template_redirect, rendering) with
their times; every query, error, warning and uncaught exception names the hook that was running
and the plugin or theme behind it; and the request summary counts queries, query time and problems
per plugin and theme. No callback is wrapped, so `remove_action()` keeps working.

Laravel and Symfony requests are call trees of their phases too
([request trace](design/request-trace.md)). Laravel: bootstrap, global middleware, the controller
(route middleware included), rendering from the first view, sending the response, terminating,
marked by Laravel's own events (`bootstrapped: …BootProviders`, `RouteMatched`, `composing: *`,
`RequestHandled`, `Terminating`). Symfony: boot, `kernel.request`, the controller, rendering from
the first Twig template, `kernel.view`, `kernel.exception`, `kernel.response`, `kernel.terminate`,
marked by Glint's own first listener on each kernel event and a Twig profiler extension. Every
query, exception and log says whose code it was (`component`: `package vendor/name`, `app`, absent
for the framework), and the root of each request, queue job and Messenger message lists queries,
query time and problems per component. Nothing of the app's is wrapped, so `Event::forget()` and
`removeListener()` keep working.
`Glint\WordPress` adds `post()`,
`user()`, `query()`, `hooks('save_post')`, `template()`, `conditionals()`, `options()` and
`queries()` for code. A production site is left alone, and `GLINT_WP` chooses what to report.

Django, Flask, FastAPI and Starlette requests are call trees of their phases too
([request trace](design/request-trace.md)): Django's middleware, the view by its dotted path, the
first template it renders and response middleware; Flask's before request, the view, rendering,
after request and teardown; Starlette's middleware, FastAPI's dependencies (when the route has
any), the endpoint and the response. Every query, exception and log record names its component:
`app shop` for the project's own code (a Django app by its label, otherwise the top-level module),
`package name` for a third-party package in site-packages, none for the framework itself. An
exception goes under the phase it escaped from. The request's root, and the root of each Celery
task and RQ job, sums up per component (`components`: queries, query time, warnings and errors,
busiest first). Phases come from Django's own handler methods and Template.render, Flask's
dispatch and teardown methods and its `before_render_template` signal, Starlette's `Route.handle`
and FastAPI's `solve_dependencies`; no view, receiver or middleware of the app is wrapped.

Express requests are a call tree too (`docs/design/request-trace.md`): each middleware by its
function name when it took a millisecond or sent something (the quick ones fold into one
`middleware` phase), the route, `res.render`, the app's error handler and the response, each the
parent of what ran in it. Every query, exception, failed `fetch()` and handled error log names its
component (`app`, `package name`, nothing for the framework) and the root counts queries, query
time and problems per component. Only Layer's dispatch methods and `res.render` are wrapped, so
the app's middleware keep their identity. Next.js, Fastify and Koa get the components without
phases: Next.js gives its render timings only to an OpenTelemetry tracer, which Glint leaves to
the app (export it to the OTLP receiver to see them).

### Replaying a request, and a test from it

Each request run also keeps the request's headers and body (up to 64 KB, multipart uploads left
out), with passwords, tokens, cookies and keys redacted like everything else. On the request in
the window:

- **Copy as curl** gives the request as a command. Each redacted value is a shell variable, so
  `curl` stops with "redacted by Glint, set PASSWORD" until you export it.
- **Replay** sends it again to the same address and shows the answer as a new run, listed under
  the original ("Replayed 2 min ago: 200 in 9 ms, Open"). Glint asks for the redacted values first
  (they go to the app in that request only and are not stored), asks before sending anything but
  GET, HEAD or OPTIONS again, and replays only to this machine: `localhost`, `127.0.0.1`, `::1` or
  `host.docker.internal`, never another host.
- **Copy as test** gives a regression test that sends the recorded request and fails while the app
  still answers 5xx: pytest with `requests`, Jest or Vitest with `fetch`, or PHPUnit (Laravel's
  HTTP test helpers in a Laravel app), node:test or Mocha with `node:assert`. The runner is decided: the one you chose for the project, else the runner Glint saw run its tests (or a test command that passed), else its files (`artisan`, `phpunit.xml`, `package.json`'s test script and dependencies, `vitest.config.*`, `jest.config.*`, `pytest.ini`, `pyproject.toml`), else the language of its events. 
  The quiet menu next to the button shows that runner and picks another for the project.
  On an exception whose frame recorded its values, **Copy as test** gives a unit test that
  calls that function with them.

Glint never writes a test into your project: you paste it. Redacted values become environment
variables the test reads, and each test names the Glint run it came from. A coding agent gets the
same through MCP: `glint_runs run=<run> action=curl` or `action=replay`, and
`glint_last_error action=test`. The rules are in [PROTOCOL.md §7.3](PROTOCOL.md).

## Any language through OpenTelemetry

Go, Java and Kotlin, .NET, Ruby and Rust have no Glint SDK yet. Their OpenTelemetry
instrumentation reports to Glint instead: glintd takes OTLP over HTTP on its own port, so point the
exporter there and keep everything else as it is.

```bash
export OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:23600
export OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf
export OTEL_SERVICE_NAME=shop          # the project in Glint
```

gRPC (port 4317) is not taken, so set the protocol when an SDK defaults to it. Protobuf and JSON
are both read, plain or gzip. No header is needed: glintd takes OTLP without `X-Glint` from programs
on this machine and never from a browser (docs/PROTOCOL.md §1). glintd also listens on the
standard OTLP port, `127.0.0.1:4318`, unless a collector already owns it.

| Language | What to run |
| --- | --- |
| Java, Kotlin | the [Java agent](https://opentelemetry.io/docs/zero-code/java/agent/): `java -javaagent:opentelemetry-javaagent.jar -jar app.jar`, no code change. Spring, servlet containers, JDBC, HTTP clients and logging are instrumented. Add `OTEL_METRICS_EXPORTER=none` to skip metrics. |
| .NET | [automatic instrumentation](https://opentelemetry.io/docs/zero-code/dotnet/): run the app through `instrument.sh` (or the PowerShell module), no code change. ASP.NET Core, HttpClient, SQL clients and `ILogger` are instrumented. |
| Go | Go has no agent: wrap the handler in `otelhttp.NewHandler`, set up the SDK with the `otlptracehttp` exporter (and `otlploghttp` with the slog bridge for logs). `examples/otel/go/main.go` is a complete service in about 100 lines. Record errors with `span.RecordError(err, trace.WithStackTrace(true))` to get the stack. |
| Ruby | the gems `opentelemetry-sdk`, `opentelemetry-exporter-otlp` and `opentelemetry-instrumentation-all`, and one initializer: `OpenTelemetry::SDK.configure { \|c\| c.use_all }`. Rails, Rack, Sinatra, ActiveRecord and Net::HTTP are instrumented. |
| Rust | `opentelemetry-otlp` with the `http-proto` feature, and `tracing-opentelemetry` so existing `tracing` spans and events are exported. |
| Python, Node | Glint's own capture records more (values of the failing frame, the line behind each query), but `opentelemetry-instrument` and `@opentelemetry/auto-instrumentations-node` work too. |

What arrives, by the same rules as the framework integrations:

- A trace is a run. Its root span is the run's summary: an HTTP server span reads `GET
  /orders/{id} → 500` with method, route, URL, status and time, labelled with the runtime (`Go
  (OpenTelemetry)`). A 5xx fails the run.
- Child spans are the call tree under it. A database span (`db.query.text` or `db.statement`)
  is a SQL query with its statement and time. An outgoing HTTP call that failed is a failed
  request: a warning for 4xx, an error for 5xx and connection errors.
- An exception recorded on a span (`exception` events) is an exception with its stack, read from
  the runtime's own format (Java, Kotlin, .NET, Go, Ruby, Python, Node), library and runtime
  frames marked, and located at the first frame of your code. An exception recorded on every
  span it crossed is kept once per trace. A span with an error status and no exception is the
  failure itself.
- Log records at ERROR and above are errors the program caught and logged (handled, like
  `logger.exception()`); one that carries an exception (`log.error("…", e)`, `LogError(ex, …)`) is
  that exception. INFO and WARN records are kept only inside a run, at most 100 per trace in one
  export, and anything below INFO or outside a trace is dropped: Glint is not a log store.
  Metrics are accepted and dropped.
- The project is `service.name`. Without one (the SDK's `unknown_service`), it is the git
  repository of the program's folder, when the resource names it (`process.executable.path`, or
  `process.working_directory` set in `OTEL_RESOURCE_ATTRIBUTES`). The runtime comes from
  `telemetry.sdk.language`, the line of code from `code.*` attributes or the first frame of your
  code.

`python3 examples/otel/check.py` runs the examples in `examples/otel/` (a Go service with
otelhttp, a Flask app under `opentelemetry-instrument`, a Java service under the Java agent)
against a sandbox glintd and checks what arrives; a language whose toolchain is missing is
skipped. The full mapping is in `docs/mappings/otlp.md`.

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

To run an Electron app hidden, stop it after a while and see what failed, use `glint run`
(see [Running a program with glint run](#running-a-program-with-glint-run)).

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

## Examples

`sdks/js/src/vite.js` is a Vite plugin that puts the browser script on dev server pages and nothing
in a production build. `examples/frameworks/` holds a small app for each framework (Electron and electron-vite included), and
`python3 examples/frameworks/check.py` runs the ones whose toolchain is installed against a sandbox
glintd and checks what arrives.

## Test runs

A failing test is not a crash: the runner catches it, prints `FAIL` and goes on, so an app with
good tests used to show almost nothing in Glint. The global install now reads the results from the
runner itself. No reporter, plugin or config goes into your project:

| Runner | Hooked through | How |
| --- | --- | --- |
| pytest (and pytest-xdist) | the Python shim, when pytest loads | a plugin registered on pytest's config |
| unittest, Django's test runner | the Python shim | `TestResult` failures, errors and the end of the run |
| jest | the Node shim, when the script is jest | one more reporter next to the project's own |
| vitest | the Node shim, when the script is vitest | the built-in reporters' end-of-run |
| mocha | the Node shim, when the script is mocha | the runner's `fail`, `pass` and `end` events |
| `node --test` | the Node shim, in each test file's process | the results that process streams to the runner |
| Playwright Test | the Node shim, when the command is `playwright test` | each worker sends its finished attempts to the runner, which decides per test and sends at exit |
| Cypress | opt-in, one line in `cypress.config` (below) | `after:spec` for each failure and `after:run` for the summary |
| PHPUnit 10+, Pest | the PHP prepend file, when the script is phpunit or pest | the results PHPUnit keeps, read when it exits |

Each failing test becomes a `core.exception` labelled `test failed`, with `payload.test`: the test's
name, the file and line of the assertion that failed, `expected` and `actual` when the runner
compared two values (for PHPUnit and Pest also read from the message when PHPUnit keeps no
comparison: `assertSame` on numbers, `toBe()`, `false is true`, a diff, Mockery call counts), and
the runner. The error and its stack are the exception's own, so the
failure groups with the same error seen elsewhere, and `glint_last_error` and the Claude Code hook
show it like any other. Passing tests are not sent one by one: the run ends with one root
`core.measure` named like `pytest: 2 failed, 41 passed in 3.2 s`, with the counts in
`payload.test`. Runs named that way are of kind `test` (Test runs in the run menu). The runner
sets `GLINT_RUN` for the processes it starts, so workers and a server a test starts report into the
same run. `GLINT_TESTS=off` turns it off.

Playwright names each failure by its title path (`cart › total is wrong`), with the file and line,
the failing step (`test.step` title), the retry number and the project. Expected and actual come from
the matcher. A test that fails and then passes on a retry is flaky, not failed: it is counted in the
summary (`playwright: 1 failed, 1 flaky, 2 passed, 1 skipped in 3.1 s`) and not sent as a failure.
Passing tests are not sent. A test that opens a browser is captured the same way.

Cypress runs its specs in a browser, and its Node side runs in a process the global shim does not
reach, so it needs an opt-in in `cypress.config.js`: a few lines in `setupNodeEvents`, which load the
installed SDK copy and call `cypressEvents(on)`:

```js
const { homedir } = require("node:os");
const { join } = require("node:path");
const { pathToFileURL } = require("node:url");

module.exports = defineConfig({
  e2e: {
    async setupNodeEvents(on, config) {
      const { cypressEvents } = await import(pathToFileURL(join(homedir(), ".glint/sdk/js/src/tests.js")).href);
      cypressEvents(on);
      return config;
    },
  },
});
```

For any other runner, or PHPUnit 9, run the command with `glint run` (below), or send JUnit XML
files you already have with `glint junit build/test-results/test/*.xml`.

## Apps that log to files instead of throwing

An app that catches its errors and writes them to a log never crashes, so nothing of it reached
Glint. Glint takes only errors from those logs, never info, debug or warning lines: it is not a log
collector. What it takes carries `meta.handled: true`: a failure, grouped into problems by
signature like any other, shown in Problems as "handled: caught and logged, not a crash", and left
out of the status line's "what needs you".

Logger hooks, with no code:

| Language | What |
| --- | --- |
| Python | `logging` at ERROR and up, `logger.exception()` with its traceback |
| Node | `console.error` called from the app's own code (a library's own messages stay out), pino at error and fatal, winston at error, electron-log at error. At most 30 a second. |
| PHP | Laravel's log |

One line of integration, where the app builds its logger:

```php
$logger->pushHandler(new \Glint\MonologHandler()); // Monolog outside Laravel
```

An app that reports failures with `console.log` or `console.warn` (a self-test printing
`[selftest] FAIL …`): set `GLINT_LOG_PATTERN` to a regex, and matching lines count as handled
errors too.

```bash
GLINT_LOG_PATTERN='\] FAIL' npm start
```

An app that writes errors to a file of its own (an Electron app's `background.log` in its
userData folder), and PHP's `error_log()` going to a file, are read with `glint tail`:

```bash
glint tail ~/Library/Application\ Support/MyApp/background.log
glint tail app.log --error-pattern '^\[selftest\] FAIL' --ok-pattern '^\[selftest\] ok'
```

It follows the file from its end (`--from-start` to read what is there, `--once` to stop at the
end), waits for a file the app creates later, and starts over when the file is rotated or
truncated. Everything one `glint tail` sends is one run. It keeps a stack trace with the line it
belongs to (Python tracebacks, JavaScript, PHP and Java stacks), and sends each record at error
level, or holding an exception, as a handled event; a record with a stack becomes a
`core.exception` with its frames.

`glint tail` and `glint pipe` read levels conservatively, because a passing line listed as a
problem is worse than a missed failure: an upper-case `FAIL`, `FAILED` or `FAILURES`, a line
starting with ✗ or ✖, a failure count above zero (`2 failed`, `Failures: 1`), or an error word
(`ERROR`, `Exception`, `fatal`) are errors; `error: null`, `errors=0`, `no errors`, `0 failed`, and
lines that also say ok, pass or ✓ are not. For formats it cannot read, `--error-pattern` and
`--ok-pattern` decide.

## Running a program with glint run

`glint run` starts a program, stops it, and says what failed while it ran. It is meant for coding
agents, which need to run a test command, or start an Electron app without it opening windows over
your work:

```bash
glint run -- npm test
glint run -- npx playwright test
glint run --timeout 20 -- npm start
glint run --timeout 30 -- npx electron-vite dev
```

- Everything the program and the processes it starts send goes into one Glint run.
- For a test command, the runners Glint hooks into report each failing test themselves. For any
  other, when the command ends Glint reads the JUnit XML files it wrote under the current folder,
  else the common `FAIL` and summary lines of its output (pytest, jest, vitest, Playwright, Cypress, go test, cargo
  test, PHPUnit, `node --test`, mocha, rspec), and the run gets a test summary. Output is passed
  through byte for byte; `--no-parse` leaves it unread, and the program keeps your terminal.

- An Electron app's windows are created hidden and never shown or focused, it stays out of the Dock, an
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

[Back to the README](../README.md)
