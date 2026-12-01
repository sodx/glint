# 0009: A Chrome extension carries the browser script to sites the user turns on

## Status
Accepted.

## Context
The browser script (`/v1/browser.js`) needs a `<script>` tag in the page, and a dev site with its
own host name (`shop.ddev.site`, `app.corp.internal`) also needs a `browser_origins` entry before
glintd takes its events. Linking a page to its API calls (ADR 0008) adds `traceparent` only to
same-origin calls, or to origins the page lists, because an unknown header makes a cross-origin
call need a CORS preflight the API may refuse. Issue #12 asked for less setup; the user said a
browser extension "would be cool".

The tag stays the primary way: Safari, Firefox, Playwright and CI runs, and teammates without
the extension still need it. The extension is a convenience on top, for one person's Chrome.

## Decision
- `extension/` holds a Manifest V3 extension, loaded unpacked (no store listing yet). Its
  manifest carries a public `key`, so its ID is the same everywhere:
  `lnfjipcjcibfhooimndncmjjeebbdmfe`. No private key is kept; none is needed to load it unpacked.
- Per site, opt-in: the popup's switch asks Chrome for access to that one origin
  (`optional_host_permissions`) and registers a content script for it
  (`chrome.scripting.registerContentScripts`). Nothing runs on sites that are not turned on.
- The content script (isolated world, `document_start`) asks the service worker for the page's
  trace and project, then adds `<script src="<glintd>/v1/browser.js" data-transport="event"
  data-trace=… data-project=…>` to the page. The page's HTML is not edited.
- With `data-transport="event"` the browser script does not post to glintd itself: it hands each
  batch to the content script as a DOM `CustomEvent` (`glint:events`), which passes it to the
  service worker, which posts it to glintd. The page's origin never talks to glintd, so no
  `browser_origins` entry is needed. This is the same seam the Electron shim already uses
  (`window.__glintElectron`).
- glintd's guard takes `POST /v1/events` (and its preflight) from the origins in a new setting,
  `extension_origins`, and nothing else from them. Its default is this extension's origin,
  `chrome-extension://lnfjipcjcibfhooimndncmjjeebbdmfe`, so it works with no setup; emptying the
  list turns it off. Entries must look like `<browser>-extension://<id>`.
- Trace: the service worker makes one W3C trace per document (`webNavigation.onCommitted`, or
  the content script's first message, whichever is first; keyed by `documentId`) and sets one
  `declarativeNetRequest` session rule for the tab: `traceparent: 00-<trace>-<span>-01` on
  `xmlhttprequest` requests (fetch and XHR) initiated by the site's own host. The rule changes
  headers below CORS, so cross-origin API calls are linked with no preflight. Chrome requires
  host access to the API's origin for that: one more switch in the popup asks for all sites.
  The page's run is `browser-<trace>`, as with the tag.
- The popup shows whether glintd answers, the switch, the project name (default: the host's
  first label), the last failure seen on this tab (the service worker reads each batch it
  forwards), and opens the page's run in Glint (`#/project/<p>/runs/browser-<trace>`). The tab's
  badge counts its failures.

## Consequences
- A page with a strict `script-src` that does not allow `http://127.0.0.1:23600` blocks the
  script; the console says so. Bundling a copy of the script into the extension would avoid
  that, but it would drift from the glintd that serves it, so it is left until someone needs it.
- The script tag is added after a round trip to the service worker, so an error thrown by the
  page's first inline script can be missed. The tag has the same gap when it is not first.
- `glint.pause()` still waits through the page's own origin, so it works only on origins glintd
  already accepts; the extension carries events only.
- The rule's span id is the same for every call of a page; server SDKs read only the trace id.
  A page that sets its own `traceparent` (an OpenTelemetry web SDK) has it replaced while the
  extension is on.
- The first requests of a page can go out before the rule for its new trace is set; they are not
  linked. The rule is removed when the tab navigates, so they are never linked to the old page.
- Anyone who loads an extension with the same public key gets the same ID. Loading unpacked
  extensions already needs developer mode and gives far more than writing events, so this is
  accepted; the setting can be emptied.
