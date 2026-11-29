# Framework integrations

The global SDK shims that `glint install` sets up (`sdks/global/`) hook into web frameworks when
they load, with no package, middleware or settings in the app. They emit existing kinds only.
This page is their manifest: what each one sends and how it gets in.

## The request

Every integration gives each request a run of its own (`run` is new per request, also in long
lived Python and Node processes) and one root event, sent when the response is done:

| Field | Value |
| --- | --- |
| `kind` | `core.measure` |
| `payload.name` | `GET /orders/{customer} → 500 · OrderController@index` |
| `payload.duration_ms`, `memory_bytes` | wall time of the request, peak memory of the process |
| `payload.method`, `url`, `route`, `status`, `queries`, `sql_ms` | the request; `route` is the pattern, not the path |
| `payload.request` | what a replay needs: `headers`, `body` (first 64 KB; base64 when not UTF-8; multipart left out), `body_truncated`, `body_bytes`, `body_skipped`. Secrets are redacted by glintd ([PROTOCOL §7.3](../PROTOCOL.md)) |
| `payload.replay_of` | the run this request replays, when glintd sent it (`X-Glint-Replay-Of`) |
| `payload.action`, `view`, `views` | Laravel controller action and Blade views; Django and Flask view; FastAPI endpoint |
| `meta.label` | `Laravel`, `Laravel job`, `Symfony`, `Symfony job`, `Django`, `Flask`, `FastAPI`, `Starlette`, `Express`, `Next.js`, `Node HTTP` |
| `meta.level` | `error` when the status is 5xx or a job failed |
| `origin` | the controller method, view function or job `handle()` when known |

## The task or job

Queue workers give each task or job a run of its own (`python-job-<ulid>`, `php-job-<ulid>`) with
a `core.measure` root sent when it ends. A task run inline inside a request (Laravel's sync
driver, Celery's eager mode, RQ with `is_async=False`) nests under the request instead.

| Field | Value |
| --- | --- |
| `payload.name` | `task shop.tasks.send_mail` (Celery), `job shop.jobs.resize` (RQ), `job App\Jobs\SendInvoice` (Laravel, Symfony Messenger); ` → failed` when it raised, ` → retry` for a Celery retry |
| `payload.status` | `done`, `failed`, `retry` |
| `payload.task` or `payload.job`, `id` | the task name or job function or class, and its id |
| `payload.queue`, `args`, `kwargs`, `retries`, `eager` | Celery: routing key, arguments (encoded like values), retries so far, eager mode. RQ: the queue, `args`, `kwargs` |
| `payload.transport`, `handler`, `will_retry` | Symfony Messenger: the receiver, the handler that ran, whether it will be retried |
| `payload.duration_ms`, `memory_bytes`, `queries`, `sql_ms` | like a request |
| `meta.label` | `Celery task`, `RQ job`, `Laravel job`, `Symfony job` |
| `meta.level` | `error` when it failed |
| `origin` | the task function, the job function, the job's `handle()`, the Messenger handler (else the message class) |

The exception it raised is one `core.exception` in its run, `meta.label` `Celery`, `RQ`, `Laravel`
or `Symfony`, with `context.task` and `task_id`, `context.job` and `job_id`, or `context.job`.
The worker's own log line of the same failure is not sent again.

Everything sent while the request runs (SQL, logs, exceptions, `glint()` markers, `measure()`)
names the root as `parent`, so the UI shows the request as a call tree.

## Other events

| Kind | When | Payload extras |
| --- | --- | --- |
| `sql.query` | every query | `sql`, `bindings`, `duration_ms`, `rows`, `conn`; `error` and `meta.level: error` when it failed; Laravel adds `caller`. `origin` is the first frame of the app's own code (outside `vendor/`, `site-packages`, `node_modules`). |
| `core.exception` | an exception the framework catches | `context`: method, url, route, view or action, input (Laravel, secrets hidden), job |
| `core.log` | Laravel `Log::`; Python `logging` records (INFO and up of the app's loggers, WARNING and up of the frameworks'; outside a framework request, ERROR and up of any process, through the global shim) | `fields`, `logger` |
| `core.exception` (`meta.label: logged`) | Python, outside a framework request: a record with `exc_info` (`logging.exception()`), an error the program caught, logged and went on from | `context.log` (the log message), `context.logger` |
| `http.request` | an outgoing call that failed: connection error, 4xx, 5xx | `method`, `url`, `status`, `error`, `duration_ms`; `meta.level` is `warn` for 4xx, else `error`. A connection refused by this machine (`localhost`, `127.*`, `::1`, `*.localhost`), usually a check polling a server that is still starting, has `refused: true` and `meta.level: warn`: not a failure. |

## How each one gets in

| Framework | Entry | Hooks |
| --- | --- | --- |
| Laravel | `autoload.php` finds `artisan` and `vendor/laravel/framework` above the script; `src/laravel-env.php` defines `env()` before Laravel does, and its first call attaches to the application | events `QueryExecuted`, `MessageLogged`, `RouteMatched`, `RequestHandled`, `composing: *`, HTTP client `ResponseReceived` and `ConnectionFailed`, queue `JobProcessing`, `JobProcessed`, `JobFailed`; `reportable()` on the exception handler. `artisan serve` gets a router that loads the prepend file, which PHP skips for router scripts. With a cached configuration, `LaravelServiceProvider` (Composer package discovery) attaches instead. |
| Symfony | `autoload.php` finds `bin/console` and `vendor/autoload_runtime.php` above the script; when the app runs on the default `SymfonyRuntime` and `APP_RUNTIME` is unset, it sets `APP_RUNTIME` to `Glint\SymfonyRuntime` (`src/SymfonyRuntime.php`), whose `getRunner()` hands the kernel to `src/Symfony.php` | after booting the kernel, `event_dispatcher` listeners: `kernel.response`, `kernel.exception` (4xx `HttpExceptionInterface` left out), `console.error`, Messenger `WorkerStartedEvent`, `WorkerStoppedEvent`, `WorkerMessageReceivedEvent`, `WorkerMessageHandledEvent`, `WorkerMessageFailedEvent` (`HandlerFailedException` unwrapped); every DBAL connection of the `doctrine` registry not yet connected gets a driver middleware (`src/SymfonyDoctrine.php`, DBAL 3.2+ and 4). SQL a Messenger worker runs between messages (polling its transport) is not sent. Off for `APP_ENV` `prod` or `production`. |
| Django | `sys.meta_path` hook on `django.core.handlers.base` | `BaseHandler.get_response` and `get_response_async`; `connection_created` adds an `execute_wrapper`; `got_request_exception` |
| Flask | hook on `flask` | `Flask.wsgi_app`, `full_dispatch_request` (route), `handle_exception` |
| FastAPI, Starlette | hook on `starlette.applications` | `Starlette.__call__` for HTTP scopes |
| SQLAlchemy | hook on `sqlalchemy` | `Engine` events `before_cursor_execute`, `after_cursor_execute`, `handle_error` |
| requests, httpx | hooks on `requests`, `httpx` | `Session.send`, `Client.send`, `AsyncClient.send` |
| Celery | hook on `celery.signals` | `task_prerun`, `task_failure`, `task_postrun` (every pool); Django's SQL is hooked at the first task when the request handler never loaded |
| RQ | hook on `rq.job` | `Job.perform` (forking `Worker`, `SimpleWorker`, `is_async=False`); events are flushed when a job ends, since the work horse leaves with `os._exit` |
| Python `logging` | hook on `logging` (light: nothing is imported below ERROR) | the log record factory, chained; framework requests take over with INFO and up |
| Node servers | `global.mjs` | `emit("request")` of `http.Server` and `https.Server`, in an `AsyncLocalStorage` context; an Express app gets an error middleware before its first error handler; `console.error(err)` during a request reports `err` (Next.js prints route errors this way) |
| fetch | `global.mjs` | `globalThis.fetch` |
| pg, mysql2, node:sqlite, better-sqlite3, @prisma/client | `module.registerHooks` resolve hook (`Module._load` on older Node) | `Client.prototype.query`; `Connection.prototype.query` and `execute`; `StatementSync` `run`, `get`, `all` and `DatabaseSync.exec`; better-sqlite3 `Database.prototype.prepare` and `exec`, and its statements' `run`, `get`, `all` and `iterate` (the statement's SQL from `prepare` or its `source`); `@prisma/client` `PrismaClient` (the constructor adds a `query` event log unless an adapter is given, and wraps the client's models and raw queries to take the caller's line, and each query is recorded when its operation settles). Pools pass the caller's line through the async context. |
| Vite | `glint-sdk/vite` plugin in `vite.config.js` | `transformIndexHtml` on the dev server only (`apply: "serve"`) |
| React Native, Expo | `withGlint()` from `glint-sdk/metro` in `metro.config.js`, which wraps Metro's Babel transformer; or `import "glint-sdk/react-native"` in `index.js` | in the app (`src/react-native-core.js`, appended to `Libraries/Core/InitializeCore.js` in development bundles only): `ErrorUtils.setGlobalHandler`, chained and kept on top of handlers set later; `console.error` and `console.warn` (unhandled rejections reach `console.error` as an `Error` whose `cause` is the reason; older versions warn "Possible unhandled promise rejection"); `XMLHttpRequest.prototype.open` and `send`, which `fetch` uses. Stacks go through Metro's `/symbolicate`. A phone on Wi-Fi gets the phones listener's port and token from Metro (`/glint/devices`). In Metro: the transformer's errors (syntax), the reporter's `bundling_error` and failed `.bundle` responses (`server.enhanceMiddleware`). |

Switches: `GLINT_LARAVEL=off`, `GLINT_SYMFONY=off`, `GLINT_FRAMEWORKS=off` (Python and Node), and the SDK's own
`GLINT_ENABLED`, `APP_ENV=production` and `NODE_ENV=production`.

## Checking them

`python3 examples/frameworks/check.py [names]` starts a sandbox glintd, runs each example app in
`examples/frameworks/` with the SDKs from this checkout, sends it requests and checks the events
above. A framework whose toolchain is missing is skipped with the reason.
