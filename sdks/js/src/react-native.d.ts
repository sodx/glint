// The global glint() of a React Native app in development. withGlint() needs no import, so
// TypeScript learns about the global from this file: add "glint-sdk/react-native" to
// compilerOptions.types, or `/// <reference types="glint-sdk/react-native" />` in a .d.ts file.
import type { Entry, Level } from "./index.js";

export interface GlintReactNative {
  /** Sends each value as its own `core.value` event. */
  (...values: unknown[]): Entry;
  log(message: unknown, fields?: Record<string, unknown> | null, level?: Level): Entry;
  table(rows: Iterable<unknown>, columns?: Iterable<string>): Entry;
  exception(error: unknown): Entry;
  /** Runs `fn` (sync or async), sends its duration, returns its result. */
  measure<T>(name: string, fn: () => T): T;
  /** Sends any kind as-is, e.g. `glint.send("x-acme.order", {...})`. */
  send(kind: string, payload: unknown, meta?: Record<string, unknown>): Entry;
  /** Sends what is queued now. */
  flush(): void;
}

declare global {
  /** Present in development bundles only; guard calls with `__DEV__` if they may ship. */
  var glint: GlintReactNative;
}
