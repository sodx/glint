export type Color = "gray" | "green" | "orange" | "red" | "blue" | "purple";
export type Level = "trace" | "debug" | "info" | "warn" | "error" | "fatal";

/** Handle for events just sent; its methods change how they are shown in Glint. */
export interface Entry {
  readonly ids: readonly string[];
  label(label: string): this;
  color(color: Color): this;
  gray(): this;
  green(): this;
  orange(): this;
  red(): this;
  blue(): this;
  purple(): this;
  small(): this;
  large(): this;
  hide(): this;
  remove(): this;
}

export interface Glint {
  /** Sends each value as its own `core.value` event. */
  (...values: unknown[]): Entry;
  log(message: unknown, fields?: Record<string, unknown> | null, level?: Level): Entry;
  table(rows: Iterable<unknown>, columns?: Iterable<string>): Entry;
  exception(error: unknown): Entry;
  /** Runs `fn` (sync or async), sends its duration, returns its result. Without Glint it only runs `fn`. */
  measure<T>(name: string, fn: () => T): T;
  /** Sends any kind as-is, e.g. `glint.send("x-acme.order", {...})`. */
  send(kind: string, payload: unknown, meta?: Record<string, unknown>): Entry;
  /** Waits until someone continues from Glint; resolves with the value they gave. Without Glint: undefined at once. */
  pause<T = unknown>(reason?: string): Promise<T | undefined>;
  /** Sends what is queued now. */
  flush(): void;
  /** Whether the browser script is on this page, so calls reach Glint. */
  active(): boolean;
}

export declare const glint: Glint;
export default glint;
