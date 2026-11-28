// process_polyfill.ts - a `process` for the shared modules that read it at run time (process.env lookups the
// bundle's DefinePlugin does not replace). Imported first by entry.ts.
const w = window as any;
if (!w.process) {
  w.process = { env: {}, platform: "android", type: "renderer", versions: {}, arch: "arm64", pid: 1, cwd: () => "/" };
}
export {};
