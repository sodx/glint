# Glint for Chrome

Sends a dev site's errors, `console.error` / `console.warn`, failed requests and `glint()` values
to Glint, with no `<script>` tag in the page and no `browser_origins` entry, and links the page's
API calls (also on other origins) to the server requests they start. Design: ADR 0009.

It complements the script tag (`docs/capture.md`), which Safari, Firefox, Playwright, CI and
teammates without the extension still use.

## Load it

Glint keeps a copy in `~/.glint/extension`: Glint.app writes it at start, and so do
`glint install` and `glint extension` (which prints the path and opens the folder). Settings →
Browser pages → Chrome extension has the same path, **Show the folder** and **Copy path**.

1. `chrome://extensions`, turn on **Developer mode**.
2. **Load unpacked**, pick `~/.glint/extension`. The folder is hidden: on a Mac press ⌘⇧G in the
   picker and paste the path.

After Glint updates, the copy is replaced (a new folder and a rename, same path) when its
manifest names an older version; press the reload arrow on Glint in `chrome://extensions` to use
it. `glint doctor` says whether the copy is this release's; `glint uninstall` removes it. Working
on the extension itself? Load this `extension/` folder instead.

Its ID is always `lnfjipcjcibfhooimndncmjjeebbdmfe` (the manifest's `key`). glintd accepts it by
default (`extension_origins` in Settings → Browser pages); empty that list to turn it off.

## Use it

Open your dev site, click the Glint icon, turn on **Send this site to Glint**. Chrome asks for
access to that site, and the page reloads. From then on every page of that site (scheme, host and
port) sends to glintd.

The popup leads with one line: the tab's last failure with **Open in Glint**, "No failures on this
page", or "Glint is not running". The badge counts the tab's failures. Under **Settings**:

- **Project**: the name the page's events go under; by default the host's first label
  (`shop.ddev.site` → `shop`).
- **Link calls to other sites too**: Chrome asks for access to all sites, so the extension may add
  `traceparent` to the page's calls to an API on another origin. Calls to the site's own origin
  are linked without it.
- **glintd address** (footer): for a glintd on another port of this machine.

## Limits

- A page whose Content-Security-Policy `script-src` leaves out `http://127.0.0.1:23600` blocks
  the script; the page's console says so.
- Errors thrown before the script loads (the page's first inline script) can be missed.
- `glint.pause()` works only on origins glintd accepts directly (localhost, `*.test`,
  `browser_origins`).
- While the extension is on, it replaces a `traceparent` the page sets itself.

## Files

- `manifest.json`: MV3; the `key` fixes the ID.
- `background.js`: sites, per-page traces, the `declarativeNetRequest` rule per tab, forwarding
  events to glintd, the tab's last failure and badge.
- `content.js`: added to turned-on sites at `document_start`; adds `/v1/browser.js` with
  `data-transport="event"` and passes its `glint:events` batches on.
- `popup.html`, `popup.css`, `popup.js`: the popup; `popup.css` copies the Glint window's tokens.
