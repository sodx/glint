// Written by `glint install`: glint() as a global in every Node process on this machine, and
// uncaught errors reported to Glint without any code. Off in production like the SDK.
//
// Node loads this file through NODE_OPTIONS=--import for every process, so nothing here may ever
// throw: a missing or broken SDK copy (a deleted ~/.glint, a half-written update) leaves the
// program running exactly as it would without Glint. Hence the dynamic imports inside try.

// Tools that run on Node but are not the program being debugged: package managers, compilers,
// linters, language servers, coding agents. They get nothing from Glint, so they load none of it
// (no start-up cost, no signal handlers). GLINT_NODE_SKIP adds names, comma separated.
const TOOLS = new Set(["npm", "npm-cli", "npx", "npx-cli", "yarn", "pnpm", "corepack", "tsc", "_tsc", "tsserver", "eslint", "prettier", "node-gyp", "claude", "typescript-language-server", "biome"]);
const TOOL_PATHS = /[\\/](@anthropic-ai[\\/]claude-code|typescript[\\/]lib|npm[\\/]bin|corepack[\\/]dist)[\\/]/;
function isTool() {
  try {
    const script = (process.argv && process.argv[1]) || "";
    const name = (script.split(/[\\/]/).pop() || "").replace(/\.[cm]?js$/, "");
    const extra = (process.env.GLINT_NODE_SKIP || "").split(",").map((s) => s.trim()).filter(Boolean);
    return TOOLS.has(name) || extra.includes(name) || TOOL_PATHS.test(script);
  } catch {
    return false;
  }
}

try {
  if (typeof process !== "undefined" && isTool()) throw "skip";
  const { default: glint, enabled, internal } = await import("./src/index.js");

  if (typeof globalThis.glint === "undefined") globalThis.glint = glint;

  // The values a failing frame held: an inspector session pauses on exceptions in the program's
  // own code for well under a millisecond and attaches its locals to the error (src/locals.js).
  if (enabled && enabled() && typeof process !== "undefined") {
    try {
      const [{ installLocals }, inspector, { isMainThread }] = await Promise.all([
        import("./src/locals.js"),
        import("node:inspector"),
        import("node:worker_threads"),
      ]);
      installLocals({ inspector: inspector.default || inspector, isMainThread, sdkUrl: new URL("./src/index.js", import.meta.url).href });
    } catch {
      // no inspector: no values, nothing else changes
    }
  }

  // Uncaught exceptions and unhandled rejections: the monitor event changes nothing about how the
  // process crashes; the report goes out synchronously, because the process exits right after.
  if (typeof process !== "undefined" && process.on) {
    process.on("uncaughtExceptionMonitor", (err) => {
      try {
        if (internal && internal.uncaught) internal.uncaught(err, "uncaught");
        else glint.exception(err).label("uncaught");
        glint.flushSync();
      } catch {
        // a debugging aid never changes what the program does
      }
    });
  }

  // Stopped by a signal (Ctrl-C, a test harness or process manager killing a dev server): what is
  // still queued or unanswered (the 500 a server answered a moment ago) would die with the
  // process. Send it synchronously, then let the signal do what it would have done: when no one
  // else listens, Node's default is to exit by that signal, so ours steps aside and re-raises it.
  // A program with its own handler keeps it; ours only flushed. Added only once the process has
  // sent something: until then listenerCount("SIGINT") is what the program set, and CLIs that
  // look at it behave as without Glint. The flush waits at most 300 ms (glintd is on loopback).
  if (typeof process !== "undefined" && process.on && process.kill && internal && internal.onFirstQueued) internal.onFirstQueued(() => {
    for (const sig of ["SIGTERM", "SIGINT", "SIGHUP"]) {
      const onSignal = () => {
        try {
          glint.flushSync(300);
        } catch {
          // a debugging aid never changes what the program does
        }
        if (process.listenerCount(sig) === 1) {
          process.removeListener(sig, onSignal);
          process.kill(process.pid, sig);
        }
      };
      try {
        process.on(sig, onSignal);
      } catch {
        // a platform without this signal
      }
    }
  });

  // Electron in development: renderers, crashed processes, a name per process, hidden runs
  // (src/electron.js). Plain Node, and Electron run as Node, skip it.
  if (typeof process !== "undefined" && process.versions && process.versions.electron) {
    try {
      const { install } = await import("./src/electron.js");
      await install();
    } catch {
      // never stop the app from starting
    }
  }

  // Test runners, with no reporter or config: jest, vitest, mocha and node --test report each
  // failing test and one summary per run (src/tests.js). Other processes only pay for a regex.
  try {
    const { install } = await import("./src/tests.js");
    await install(glint);
  } catch {
    // never stop the program from starting
  }

  // Frameworks, with no code: every HTTP server reports a run per request, Express errors, failed
  // fetch() calls and the SQL of pg, mysql2, node:sqlite, better-sqlite3 and Prisma (src/frameworks.js).
  try {
    const { install } = await import("./src/frameworks.js");
    await install();
  } catch {
    // never stop the program from starting
  }
} catch {
  // never stop the program from starting
}
