import { appendFileSync, mkdirSync } from "node:fs";

export function access(line) {
  mkdirSync("logs", { recursive: true });
  appendFileSync("logs/access.log", `${new Date().toISOString()} ${line}\n`);
}
