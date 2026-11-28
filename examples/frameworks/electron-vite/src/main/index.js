// electron-vite's main process, bundled to out/main: nothing in it about Glint.
import { app, BrowserWindow } from "electron";
import { join } from "node:path";

function createWindow() {
  const win = new BrowserWindow({ width: 640, height: 420, show: false, webPreferences: { preload: join(__dirname, "../preload/index.js") } });
  win.on("ready-to-show", () => win.show());
  // In development the page comes from Vite's dev server.
  if (process.env.ELECTRON_RENDERER_URL) win.loadURL(process.env.ELECTRON_RENDERER_URL);
  else win.loadFile(join(__dirname, "../renderer/index.html"));
}

function readPrefs(prefs) {
  return prefs.window.width; // prefs is undefined: an uncaught TypeError
}

app.whenReady().then(() => {
  createWindow();
  setTimeout(() => readPrefs(undefined), 1500);
});
app.on("window-all-closed", () => app.quit());
