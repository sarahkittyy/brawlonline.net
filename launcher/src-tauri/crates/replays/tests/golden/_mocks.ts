/* eslint-disable */
/**
 * For the golden scripts of code that logs or starts a worker thread: electron-log is replaced by
 * a log that keeps its lines, and the worker cannot start (highlight_service.ts then does the work
 * on its own thread, with the same answers).
 *
 * Import this file before the code it is for, and after the database crate's support.ts when that
 * is used too (the one loaded last answers for electron-log).
 */
import Module from "module";

/** What the code logged since the last `takeLog()`: "<level> (<scope>): <text>". */
const logged: string[] = [];
const logOf = (scope: string) => {
  const log: Record<string, unknown> = {};
  for (const level of ["error", "warn", "info", "verbose", "debug", "silly"]) {
    log[level] = (...args: unknown[]) => logged.push(`${level} (${scope}): ${args.join(" ")}`);
  }
  return log;
};
const fakeLog = { ...logOf(""), scope: (name: string) => logOf(name) };

export function takeLog(): string[] {
  return logged.splice(0, logged.length);
}

const originalLoad = (Module as any)._load;
(Module as any)._load = function load(request: string, ...rest: unknown[]) {
  if (request === "electron-log") {
    return { __esModule: true, default: fakeLog };
  }
  if (request === "utils/register_worker") {
    return {
      registerWorker: async () => {
        throw new Error("no worker thread in a golden script");
      },
    };
  }
  if (request === "threads") {
    return { Worker: class {} };
  }
  return originalLoad.call(this, request, ...rest);
};
