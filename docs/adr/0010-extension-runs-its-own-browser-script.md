# 0010: The Chrome extension runs its own copy of the browser script, first in the page

## Status
Accepted. Supersedes how ADR 0009 puts the script in the page (a `<script>` tag pointing at
`/v1/browser.js`) and its per-document trace from the service worker; the rest of 0009 stands.

## Context
ADR 0009 added a `<script src=".../v1/browser.js">` tag after a round trip to the service worker.
Tried on a page that logs, calls its API and fails while it starts, the extension saw 2 of 14
things: the tag arrives after the page's first scripts have run, so their console output,
requests and errors were never seen. A strict `script-src` blocked the tag too. 0009 kept the
tag because a copy bundled in the extension would drift from the glintd that serves it; since
then the extension ships with every Glint release (`~/.glint/extension`, copied from the CLI or
the app at start), so its copy is the release's own.

## Decision
- For each site turned on, two content scripts are registered at `document_start`: `content.js`
  in the extension's world and `main.js` + `glint.js` in the page's world (`world: "MAIN"`),
  which runs before any script of the page and is not subject to the page's CSP.
- `glint.js` is `sdks/browser/glint.js`: the CLI embeds it from there, `bundle-macos.sh` and
  `release.sh` copy it into the extension, and a test keeps `extension/glint.js` equal to it.
- `main.js` sets `window.__glintExtension`; the script then hands its batches to the content
  script (`glint:events`), makes the page's trace itself and announces it (`glint:trace`, again on
  `glint:ask`, so it gets across whichever script runs first). The content script tells the
  service worker, which sets the tab's `traceparent` rule. No attribute is added to the page's DOM
  (React would warn when it hydrates `<html>`).
- The service worker adds the site's project to events that have none; the switch "Every console
  message and request" is sent to the script as `glint:capture`.

## Consequences
- Everything the page does from its first script on is seen, also with a strict CSP.
- The rule with the page's trace is set a few milliseconds after the script starts, so a request
  made by the very first script may go out without `traceparent` (its errors are still seen).
- The extension's script is the one of the Glint release it came with, not the running glintd's;
  both update together with the app.
