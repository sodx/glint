// glint() for bundled browser code (webpack, Vite, esbuild): every call goes to the page's
// window.glint, which Glint's browser script (/v1/browser.js) defines in development. Without
// that script (staging, production, tests) each call does nothing and never throws, so calls can
// stay in the code. measure() still runs its function and returns its result.

const target = () => (typeof window !== "undefined" && typeof window.glint === "function" ? window.glint : null);

const quiet = {};
for (const m of ["label", "color", "gray", "green", "orange", "red", "blue", "purple", "small", "large", "hide", "remove"]) {
  quiet[m] = () => quiet;
}
Object.defineProperty(quiet, "ids", { value: Object.freeze([]) });

function call(fn) {
  try {
    const r = fn();
    return r && typeof r === "object" ? r : quiet;
  } catch {
    return quiet;
  }
}

export function glint(...values) {
  const g = target();
  return g ? call(() => g(...values)) : quiet;
}

for (const m of ["log", "exception", "table", "send"]) {
  glint[m] = (...args) => {
    const g = target();
    return g && typeof g[m] === "function" ? call(() => g[m](...args)) : quiet;
  };
}

glint.measure = (name, fn) => {
  const g = target();
  return g && typeof g.measure === "function" ? g.measure(name, fn) : fn();
};

glint.pause = async (reason) => {
  const g = target();
  return g && typeof g.pause === "function" ? g.pause(reason) : undefined;
};

glint.flush = () => {
  const g = target();
  try {
    if (g && typeof g.flush === "function") g.flush();
  } catch {
    // nothing to do
  }
};

/** Whether the browser script is on this page, so calls reach Glint. */
glint.active = () => target() !== null;

export default glint;
