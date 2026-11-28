// Glint's preload for Electron renderers, registered on every session by src/electron.js while
// the app runs in development. It works in sandboxed renderers (the default), where a preload may
// only require "electron", and with or without context isolation.
//
// It asks the main process whether this page is the app's own (and for the browser script), puts
// a way to send events into the page's world (window.__glintElectron: IPC to the main process,
// which sends them on), and runs the browser script there. webFrame.executeJavaScript runs it as
// the app's own code, so the page's Content-Security-Policy does not block it.
"use strict";
(() => {
  try {
    const { ipcRenderer, contextBridge, webFrame } = require("electron");
    const init = ipcRenderer.sendSync("glint:init", location.href);
    if (!init || typeof init.script !== "string") return;
    const bridge = {
      run: init.run,
      label: init.label,
      project: init.project,
      originSkip: init.originSkip,
      send: (body) => {
        try {
          ipcRenderer.send("glint:events", String(body));
        } catch {
          // the window is closing
        }
      },
    };
    if (process.contextIsolated) contextBridge.exposeInMainWorld("__glintElectron", bridge);
    else window.__glintElectron = bridge;
    webFrame.executeJavaScript(init.script).catch(() => {});
  } catch {
    // never break the app's page
  }
})();
