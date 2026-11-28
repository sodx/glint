// A small Electron app with a few bugs and nothing in it about Glint: the Node shim
// (NODE_OPTIONS=--import …/global.mjs) hooks into the main process, the renderers and the
// utility process on its own.
const { app, BrowserWindow, utilityProcess } = require("electron");
const path = require("node:path");

function createWindow() {
  const win = new BrowserWindow({
    width: 640,
    height: 420,
    show: false,
    title: "Orders",
    // The defaults Electron recommends: context isolation and a sandboxed renderer.
    webPreferences: { preload: path.join(__dirname, "preload.js") },
  });
  win.once("ready-to-show", () => win.show());
  win.loadFile("index.html");
  return win;
}

// Reads settings that are not there: a rejected promise nobody handles.
async function loadSettings() {
  const raw = await Promise.resolve(undefined);
  return JSON.parse(raw).theme;
}

function saveWindowState(state) {
  return state.bounds.width; // state is undefined: an uncaught TypeError in the main process
}

app.whenReady().then(() => {
  createWindow();
  loadSettings();
  utilityProcess.fork(path.join(__dirname, "worker.js"));
  setTimeout(() => saveWindowState(undefined), 1500);
  // EXAMPLE_QUIT_AFTER: end on its own (the check's direct run); otherwise run until closed.
  const after = Number(process.env.EXAMPLE_QUIT_AFTER || 0);
  if (after) setTimeout(() => app.quit(), after * 1000);
});

app.on("window-all-closed", () => app.quit());
