// Electron, with no code in the app: the global shim (sdks/global/global.mjs) calls install() in
// Electron's main process and in its utility processes, which Electron starts with the same
// NODE_OPTIONS as any Node program while the app runs in development (`electron .`, electron-forge,
// electron-vite). A packaged app ignores NODE_OPTIONS (and its nodeOptions fuse may forbid it), so
// none of this ever runs in a build that ships; install() also checks app.isPackaged.
//
// - Main process: glint() and uncaught errors come from the Node shim as usual; this adds
//   unhandled promise rejections (Electron only prints those), renderer and utility processes
//   that crash, and a first event that names the run "Electron main".
// - Renderers: a preload registered on every session (src/electron-preload.cjs) runs the browser
//   script (sdks/browser/glint.js) in the page's own world, so window.glint(), uncaught errors,
//   console.error and failed requests are reported like a dev page in a browser. The page sends
//   nothing over the network: events go to this process over IPC, which is why neither the
//   page's CSP nor its file:// origin matters. Only pages of the app itself get it (file:, custom
//   schemes such as app://, and local dev servers), never a site on the internet a window opens.
// - Each process is its own run, named "Electron main", "Electron renderer: index.html" or
//   "Electron utility: worker.js", and every event says which one in origin.thread.
// - `glint run` (GLINT_ELECTRON_HIDDEN=1): windows are created hidden and never shown or focused,
//   the dock icon stays away, and userData is a temporary folder (GLINT_ELECTRON_USER_DATA), so
//   an agent can run the app while the developer keeps working, next to their own copy of it.
//
// GLINT_ELECTRON=off turns all of it off. Off when the SDK is (NODE_ENV=production).

import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import glint, { internal } from "./index.js";

const { config, ulid, emit, forward, uncaught } = internal;
const PRELOAD = fileURLToPath(new URL("./electron-preload.cjs", import.meta.url));
// The browser script: ~/.glint/sdk/js/browser/glint.js (written by `glint install`), or
// sdks/browser/glint.js in the repository.
const BROWSER = ["../browser/glint.js", "../../browser/glint.js"].map((p) => fileURLToPath(new URL(p, import.meta.url)));
const MAX_IPC_BYTES = 1 << 20;
let installed = false;

const isOff = () => !config.enabled || /^(0|off|false|no)$/i.test(process.env.GLINT_ELECTRON || "");
const quiet = (fn) => {
  try {
    return fn();
  } catch {
    return undefined; // a debugging aid never changes what the app does
  }
};

/** Called by the global shim when process.versions.electron is set. */
export async function install() {
  if (installed || isOff() || process.env.ELECTRON_RUN_AS_NODE) return;
  installed = true;
  if (process.type === "utility") return utility();
  if (process.type !== "browser") return;
  let electron;
  try {
    electron = await import("electron");
    electron = electron.default || electron;
  } catch {
    return;
  }
  if (!electron || !electron.app || electron.app.isPackaged) return;
  main(electron);
}

function utility() {
  config.origin = { ...config.origin, framework: "electron", thread: "utility" };
  const script = process.argv.find((a, i) => i > 0 && /\.[cm]?[jt]s$/.test(a));
  name(`Electron utility${script ? ": " + path.basename(script) : ""}`, script || "utility process");
}

/** The run's first event, which names it in Glint. */
function name(label, message) {
  emit("core.log", { message }, { level: "debug", label }, undefined, {});
}

function main(electron) {
  const { app, ipcMain } = electron;
  config.origin = { ...config.origin, framework: "electron", thread: "main" };
  name("Electron main", `${quiet(() => app.getName()) || "app"} (Electron ${process.versions.electron})`);

  // Electron only prints an unhandled rejection in the main process; report it, and keep the
  // message it would have printed (a listener of our own stops Electron's).
  process.on("unhandledRejection", (reason) => {
    quiet(() => uncaught(reason, "unhandled rejection"));
    quiet(() => console.error("Unhandled promise rejection:", reason));
  });

  if (process.env.GLINT_ELECTRON_HIDDEN === "1") quiet(() => hidden(electron));

  // A crashing process says nothing itself. While the app quits (also when `glint run` stops
  // it), helpers that end are no news.
  let quitting = false;
  quiet(() => app.on("before-quit", () => (quitting = true)));
  quiet(() => process.on("exit", () => (quitting = true)));
  quiet(() =>
    app.on("render-process-gone", (_e, wc, details) => {
      if (quitting || (details && ["clean-exit", "killed"].includes(details.reason))) return;
      emit("core.log", { message: `renderer process gone: ${details && details.reason} (exit code ${details && details.exitCode})`, fields: { url: quiet(() => wc.getURL()) } }, { level: "error", label: "renderer gone" }, undefined, {});
    }),
  );
  quiet(() =>
    app.on("child-process-gone", (_e, details) => {
      if (quitting || !details || ["clean-exit", "killed"].includes(details.reason)) return;
      emit("core.log", { message: `${details.type} process gone: ${details.reason} (exit code ${details.exitCode})`, fields: { name: details.name || details.serviceName } }, { level: "error", label: "process gone" }, undefined, {});
    }),
  );
  // Quitting ends the process before a pending request could finish.
  quiet(() => app.on("will-quit", () => quiet(() => glint.flushSync(1000))));

  renderers(electron, ipcMain, app);
}

// ---------------------------------------------------------------- renderers

/** The app's own pages: files, custom schemes, local dev servers. Not sites on the internet. */
export function ownPage(url) {
  let u;
  try {
    u = new URL(url);
  } catch {
    return false;
  }
  if (u.protocol === "file:") return true;
  if (u.protocol === "http:" || u.protocol === "https:") {
    const h = u.hostname.toLowerCase();
    return ["localhost", "127.0.0.1", "[::1]", "::1"].includes(h) || h.endsWith(".localhost") || h.endsWith(".test");
  }
  // devtools:, chrome:, chrome-error: (the page Chromium shows when a load fails), about:, data:
  // are not the app's pages; anything else is a scheme the app registered (app://, my-app://).
  return !["devtools:", "chrome:", "chrome-error:", "chrome-extension:", "about:", "data:", "blob:", "view-source:"].includes(u.protocol);
}

/** "index.html" for a file, "localhost:5173/settings" for a dev server. */
export function pageName(url) {
  try {
    const u = new URL(url);
    if (u.protocol === "file:") return path.basename(decodeURIComponent(u.pathname)) || url;
    return (u.host + u.pathname).replace(/\/$/, "") || url;
  } catch {
    return String(url);
  }
}

function renderers(electron, ipcMain, app) {
  let script = null;
  try {
    // Named like the file glintd serves, so the script's own frames are told apart from the page's.
    const file = BROWSER.find((f) => fs.existsSync(f));
    script = fs.readFileSync(file, "utf8") + "\n//# sourceURL=glint://electron/v1/browser.js\n";
  } catch {
    return; // an SDK copy without the browser script: the main process only
  }
  if (!fs.existsSync(PRELOAD)) return;

  const sessions = new WeakSet();
  const addPreload = (s) => {
    if (!s || sessions.has(s)) return;
    sessions.add(s);
    quiet(() => {
      if (typeof s.registerPreloadScript === "function") s.registerPreloadScript({ type: "frame", id: "glint", filePath: PRELOAD });
      else s.setPreloads([...s.getPreloads(), PRELOAD]);
    });
  };
  quiet(() => app.on("session-created", addPreload));
  quiet(() => app.whenReady().then(() => addPreload(electron.session.defaultSession)).catch(() => {}));

  quiet(() =>
    ipcMain.on("glint:init", (e, url) => {
      // returnValue answers the renderer the moment it is set: set it exactly once.
      const answer = quiet(() => {
        const at = String(url || quiet(() => e.sender.getURL()) || "");
        if (!ownPage(at)) return null;
        return { script, run: `js-${ulid()}`, label: `Electron renderer: ${pageName(at)}`, project: config.project || null, originSkip: process.env.GLINT_ORIGIN_SKIP || "" };
      });
      e.returnValue = answer || null;
    }),
  );

  quiet(() =>
    ipcMain.on("glint:events", (e, body) => {
      quiet(() => {
        if (typeof body !== "string" || body.length > MAX_IPC_BYTES) return;
        const list = JSON.parse(body);
        if (!Array.isArray(list)) return;
        const pid = quiet(() => e.sender.getOSProcessId());
        const out = [];
        for (const ev of list.slice(0, 500)) {
          if (!ev || typeof ev !== "object" || typeof ev.kind !== "string") continue;
          ev.origin = { ...(ev.origin && typeof ev.origin === "object" ? ev.origin : {}), framework: "electron", thread: "renderer" };
          if (pid) ev.origin.pid = pid;
          if (!ev.project && config.project) ev.project = config.project;
          out.push(ev);
        }
        forward(out);
      });
    }),
  );
}

// ---------------------------------------------------------------- hidden runs

/** `glint run`: no window is shown or focused, the app stays out of the dock, an uncaught error
    goes to stderr instead of a dialog box, userData is a temporary folder, and hidden pages run at
    full speed. */
function hidden(electron) {
  const { app, BrowserWindow, BaseWindow } = electron;
  const dir = process.env.GLINT_ELECTRON_USER_DATA;
  if (dir) quiet(() => app.setPath("userData", dir));
  for (const sw of ["disable-renderer-backgrounding", "disable-background-timer-throttling", "disable-backgrounding-occluded-windows"]) {
    quiet(() => app.commandLine.appendSwitch(sw));
  }
  if (process.platform === "darwin") {
    quiet(() => app.setActivationPolicy("accessory"));
    quiet(() => app.dock && app.dock.hide());
  }
  const noop = function () {};
  for (const C of [BaseWindow, BrowserWindow]) {
    if (!C || !C.prototype) continue;
    for (const m of ["show", "showInactive", "focus", "moveTop", "maximize", "setFullScreen", "setAlwaysOnTop", "flashFrame"]) {
      if (Object.prototype.hasOwnProperty.call(C.prototype, m)) quiet(() => (C.prototype[m] = noop));
    }
  }
  // Electron shows an uncaught main-process error in a modal dialog box: on stderr instead.
  if (electron.dialog) quiet(() => (electron.dialog.showErrorBox = (title, content) => quiet(() => console.error(`${title}\n${content}`))));
  quiet(() => (app.focus = noop));
  quiet(() => (app.show = noop));
  if (app.dock) quiet(() => (app.dock.show = () => Promise.resolve()));

  // `new BrowserWindow({show: true})` (the default) shows the window from native code, before
  // any method could be patched: the app's require("electron") gets a BrowserWindow that always
  // starts hidden. A window made some other way is hidden the moment it exists.
  // Named BrowserWindow: Electron tells its windows apart by the constructor's name
  // (BrowserWindow.getAllWindows, fromWebContents).
  const Hidden = class BrowserWindow extends electron.BrowserWindow {
    constructor(options = {}) {
      super({ ...options, show: false, webPreferences: { ...(options.webPreferences || {}), backgroundThrottling: false } });
    }
  };
  quiet(() => {
    const req = createRequire(import.meta.url);
    const Module = req("node:module");
    const load = Module._load;
    let proxy = null;
    Module._load = function (request, ...rest) {
      const got = load.call(this, request, ...rest);
      if (request !== "electron" || !got || got.BrowserWindow !== BrowserWindow) return got;
      if (!proxy) proxy = new Proxy(got, { get: (t, k) => (k === "BrowserWindow" ? Hidden : Reflect.get(t, k)) });
      return proxy;
    };
  });
  quiet(() =>
    app.on("browser-window-created", (_e, win) => {
      quiet(() => {
        if (win.isVisible()) win.hide();
      });
    }),
  );
}
