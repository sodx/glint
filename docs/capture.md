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

`sdks/js/src/vite.js` is a Vite plugin that puts the browser script on dev server pages and nothing
in a production build. `examples/frameworks/` holds a small app for each framework, and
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
| PHPUnit 10+, Pest | the PHP prepend file, when the script is phpunit or pest | the results PHPUnit keeps, read when it exits |

Each failing test becomes a `core.exception` labelled `test failed`, with `payload.test`: the test's
name, the file and line of the assertion that failed, `expected` and `actual` when the runner
compared two values, and the runner. The error and its stack are the exception's own, so the
failure groups with the same error seen elsewhere, and `glint_last_error` and the Claude Code hook
show it like any other. Passing tests are not sent one by one: the run ends with one root
`core.measure` named like `pytest: 2 failed, 41 passed in 3.2 s`, with the counts in
`payload.test`. Runs named that way are of kind `test` (Test runs in the run menu). The runner
sets `GLINT_RUN` for the processes it starts, so workers and a server a test starts report into the
same run. `GLINT_TESTS=off` turns it off.

For any other runner, or PHPUnit 9, use `glint run`:

```bash
glint run -- npx playwright test
glint run -- go test ./...
glint junit build/test-results/test/*.xml
```

`glint run` keeps the command's output and exit code as they are and puts everything it sends into
one run. When the command ends and no runner hook reported, it reads the JUnit XML files the
command wrote under the current folder, and as a last resort the common `FAIL` lines and summary
lines of its output (pytest, jest, vitest, go test, cargo test, PHPUnit, `node --test`, mocha,
rspec). `glint junit` sends JUnit XML files you already have.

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

[Back to the README](../README.md)
