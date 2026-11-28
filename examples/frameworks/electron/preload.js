// The app's own preload: what the page may call in the main process.
const { contextBridge } = require("electron");
contextBridge.exposeInMainWorld("orders", { version: process.versions.electron });
