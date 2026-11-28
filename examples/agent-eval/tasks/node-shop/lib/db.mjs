import { readFileSync } from "node:fs";

const cache = new Map();
export function load(name) {
  if (!cache.has(name)) cache.set(name, JSON.parse(readFileSync(new URL(`../data/${name}.json`, import.meta.url), "utf8")));
  return cache.get(name);
}
