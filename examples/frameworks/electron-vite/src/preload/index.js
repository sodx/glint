import { contextBridge } from "electron";

contextBridge.exposeInMainWorld("app", { name: "electron-vite example" });
