# 0008: A browser page and the requests it makes are linked by a W3C trace id

## Status
Accepted.

## Context
A page's fetch and the PHP (or Python, Node) request serving it arrive as two unrelated runs: the
browser script and the server SDK each pick their own run id, so "page → API request → SQL" cannot
be read as one story (issue #12). Making the server request join the page's run would mix two
processes, two kinds (browser, request) and two projects in one run, and break what a run means
everywhere else (run kind, diff, replay, findings). OpenTelemetry already solved propagation with
`traceparent`, and Glint's OTLP receiver names a trace's run `otel-<trace id>`.

## Decision
- Runs stay as they are; a W3C trace id links them. The browser script makes one per page, sends
  it as `traceparent` on same-origin calls (other origins only when listed), names its run
  `browser-<trace>` and marks its first event with `meta.trace`.
- Server SDKs read an incoming `traceparent` and set `meta.trace` on the request run (PHP on its
  first event, Python and Node on the root measure). No new kind, no protocol version change:
  `meta.trace` is an ordinary meta key (PROTOCOL.md §3, §7.4).
- glintd derives a run's `trace` on read and answers `GET /v1/runs?trace=` by scanning
  `meta.trace`; no new column. It is asked for one run's links at a time.
- The window shows the links in the run head and lists browser pages next to requests.

## Consequences
- Cross-origin API calls are not linked unless the page lists that origin, to avoid CORS failures.
- A page that sets its own `traceparent` (an OpenTelemetry web SDK) keeps it; its server requests
  then link to that trace, which may not be a Glint page run.
- The trace scan reads every stored event's JSON; with the default 100,000-event cap it is fast
  enough for one lookup. If it is not, a `trace` column with an index is the next step.
