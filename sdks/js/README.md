# glint-sdk (JavaScript / TypeScript)

Send values, logs, exceptions and timings from Node (≥ 18) or the browser to a local
[Glint](../../README.md) daemon. No dependencies, no build step, types included.

```bash
npm install /path/to/glint/sdks/js     # not published yet
```

```js
import glint from "glint-sdk";

glint(order).label("before save").orange();       // any value, structured
glint(user, req.headers);                         // several values, one event each
glint.log("payment retry", { attempt: 2 }, "warn");
glint.table(rows);
glint.exception(err);                             // class, message, frames, cause
const total = glint.measure("price", () => calc()); // sync or async; returns the result
glint.send("x-shop.cart", { items: 3 });          // any kind
await glint.flush();                              // before process.exit(), if you call it
```

Each call returns an Entry; `.label()`, `.color()` / `.red()` … `.gray()`, `.small()` / `.large()`,
`.hide()` and `.remove()` change how the events are shown.

## Pause

```js
const answer = await glint.pause(`refund ${order.total} EUR?`);
if (answer?.approve) await refund(order);
```

`pause` stops here until someone presses Continue in the Glint window, or a coding agent answers
through MCP, and resolves to the value they gave (or `undefined`). Stop rejects with `GlintStop`.
It resolves at once when Glint is off or unreachable, and on CI unless `GLINT_FORCE_PAUSE` is set.
After 5 minutes it gives up and carries on.

What `measure`'s callback sends nests under the measure, across awaits (AsyncLocalStorage), so the
window shows the run as a call tree.

## Configuration

| Env | Default | |
|-----|---------|--|
| `GLINT_URL` | `http://127.0.0.1:23600`; in a container `http://host.docker.internal:23600` | where glintd listens |
| `GLINT_ENABLED` | on, except `NODE_ENV=production` | `0` / `1` force it |
| `GLINT_PROJECT` | from the daemon (cwd name) | project name |
| `GLINT_PATH_MAP` | unset | `/app:/Users/me/shop`: container path to host path, so files open in your editor |

Or at runtime: `glint.configure({ url, enabled, project })`.

## Behaviour

- Calls never throw and never wait for the network. Events made in one synchronous block go
  out in one request.
- Objects keep their fields and type name; cycles, NaN/Infinity, BigInt, Map/Set, Dates,
  typed arrays and very deep values are encoded as `docs/PROTOCOL.md` §8 describes.
- If Glint is down, sending stops for 5 s at a time and events are dropped; the next event
  that gets through carries `meta.dropped`.
- Pending sends keep Node alive for at most 2 s at exit. `process.exit()` skips them; call
  `await glint.flush()` first.

## Frameworks

With the global shim (`glint install`, or `glint run`), `src/frameworks.js` reports every
request an HTTP server handles as a run, with no code in the app:

- Express: the request is a call tree of phases (each middleware by its function name when it
  took a millisecond or sent something, the rest folded into `middleware`; `route GET /path`;
  `render <view>`; `error handler <name>`; `response`), each the parent of what ran in it.
  Layer's dispatch methods and `res.render` are wrapped, never the app's own functions.
- Whose code: `sql.query` payloads, exceptions (`context.component`), failed fetches and handled
  error logs (`fields.component`) name `app` or `package name`; the framework has none. The
  root's `components` counts queries, query time and problems per component.
- Next.js, Fastify, Koa and `node:http`: the run and the components, no phases.
- Marks cost a clock read and an id, no stack walk. `GLINT_FRAMEWORKS=off` turns it off, and so
  does production.

## Conformance

```bash
glint conformance -- node sdks/js/conformance.mjs   # 20/20
```
