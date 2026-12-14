/**
 * main/bootstrap.ts operatingSystemName on many releases (os-name 5.1.0, macos-release 3.4.0).
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/platform/tests/golden/operating_system_name.golden.ts > src-tauri/crates/platform/tests/golden/operating_system_name.json
 */
import Module from "module";

// bootstrap.ts imports electron and electron-log, which this run (Electron as Node) has not got;
// operatingSystemName uses neither unless os-name throws.
const load = (Module as any)._load;
(Module as any)._load = function (request: string, ...rest: unknown[]) {
  if (request === "electron") {
    return { app: {} };
  }
  if (request === "electron-log") {
    return { __esModule: true, default: { error: () => undefined } };
  }
  return load.call(this, request, ...rest);
};

const cases: Array<[string, string]> = [];
for (const release of [
  "10.0.19045",
  "10.0.22631",
  "10.0.26100",
  "10.0.22000",
  "10.0.21999",
  "10.0.10240",
  "6.3.9600",
  "6.1.7601",
  "10.0",
  "10.1.22631",
  "11.0.30000",
  "10.0.26100.1",
  "garbage",
  "10.0.x",
  " 10.0.22631",
  "10.0.22631-extra",
]) {
  cases.push(["win32", release]);
}
for (let major = 4; major <= 27; major++) {
  cases.push(["darwin", `${major}.4.0`]);
}
for (const release of ["23", "23.4.0-beta", "x.1", "15.6.0", "16.0.0", " 24.1.0"]) {
  cases.push(["darwin", release]);
}
for (const release of [
  "6.8.0-45-generic",
  "5.15.153.1-microsoft-standard-WSL2",
  "6.1.52-valve16-1-neptune-61",
  "4.4",
  "6",
  "6.x",
  "7.0.0",
  "garbage",
  "6.8.0\nsecond line",
  "6.8rest\nline2",
  "10.12.3-arch1-1",
]) {
  cases.push(["linux", release]);
}
cases.push(["freebsd", "14.0-RELEASE"], ["sunos", "5.11"]);

async function main() {
  // os-name is an ES module: the launcher's main bundle takes it through webpack, this run through import().
  const { operatingSystemName } = await import("../../../../../src/main/bootstrap");
  // eslint-disable-next-line no-console
  console.log(
    JSON.stringify(
      cases.map(([platform, release]) => ({
        platform,
        release,
        output: operatingSystemName(platform as NodeJS.Platform, release),
      })),
      null,
      1,
    ),
  );
}
void main();
