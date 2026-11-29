# Request trace: phases, whose code, per-component summary

Every framework integration answers the same three questions about a request (or a job), the way
WordPress does since 0.2.11:

1. Where did the time go? The request is a call tree of its phases.
2. Whose code was it? Every query, error, warning and log says which component it came from.
3. Who did the most? The root names, per component, how many queries it ran, their time and its
   problems.

## The contract

**Root.** One `core.measure` per request or job, as today: the name is the request line ("GET
/orders/{id} → 500 · OrderController@show"), with its route, status, duration and query count. It
gains `components`: a list of up to 8 `{name, queries, query_ms?, problems?}`, busiest first,
where `problems` counts warnings and errors.

**Phases.** Each phase is a `core.measure` whose parent is the root and whose own id is the parent
of every event sent while it ran (queries, logs, exceptions, glint() calls, nested measures). Its
name says what ran, in the framework's words ("middleware", "routing", "controller
OrderController@show", "render orders/show.blade.php", "response"). Phases follow each other,
never overlap, and together cover the request from its first mark to the end. A phase that did not
happen is not sent. Aim for 3 to 8 phases: enough to see where time went, few enough to read.

**Whose code.** `component` on sql.query payloads, on exceptions (`context.component`), on logs
(`fields.component`) and on warnings: the first frame that is not the framework itself, named the
way its users name it:

- PHP: `package vendor/name` for vendor/ (not the framework's own packages), `app` for the
  project's own code, `plugin x`, `theme x` for WordPress.
- Python: `package name` for site-packages (not the framework), `app <top-level module>` for the
  project's own code (Django: the app label).
- Node: `package name` (or `@scope/name`) for node_modules (not the framework), `app` for the
  project's own code.

An event with no such frame (the framework itself) has no component and counts as the framework
in the summary ("Laravel", "Django", "Express").

## Rules

- Never wrap a user's callback in a way that changes its identity where the framework compares
  identities (WordPress `remove_action`, Laravel `Event::forget`). Prefer the framework's own
  events and signals; wrap only where identity is never compared, and say so in a comment.
- Marks cost microseconds: no stack walk per mark. Stack walks only for events that are sent
  anyway (queries, errors).
- Everything stays off in production, as the integration already does; the existing off switch
  turns it off too.
- A failure inside the tracing never reaches the app.
- The phases' ids come first (Transport::enter/leave in PHP, the context var in Python and
  Node), the phase measures are sent when the phase ends or when the request ends.

## Per framework (what marks the phases)

- WordPress (done): marks at the start of `muplugins_loaded`, `plugins_loaded`,
  `after_setup_theme`, `wp_loaded`, `admin_init`, `rest_api_init`, `template_redirect`, and
  `template_include`.
- Laravel: bootstrap (`bootstrapped: *` events), global middleware until `RouteMatched`, route
  middleware and controller until the first view composes (`composing: *`) or `RequestHandled`,
  rendering, terminating.
- Symfony: `kernel.request` (listeners), `kernel.controller` (the controller), `kernel.view` and
  `kernel.response`, Twig rendering when Twig is there, `kernel.terminate`. Messenger: handling.
- Django: request middleware, the view, template rendering, response middleware.
- Flask: `request_started` to the view, the view, `template_rendered`, after-request.
  FastAPI/Starlette: middleware, dependencies when measurable, the endpoint, the response.
- Celery and RQ: one job is the root; phases only when the task's framework gives marks (none
  required).
- Express: the middleware chain (each middleware layer by its function name when it took more than
  a millisecond, the rest folded into "middleware"), the route handler, the response.
  Next.js: what its instrumentation gives (route handler, render) without patching its internals.
