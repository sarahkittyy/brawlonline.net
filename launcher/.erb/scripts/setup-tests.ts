// Test setup file for Vitest: electron-log prints nothing during tests.
import log from "electron-log";

for (const transport of Object.values(log.transports)) {
  if (transport) {
    transport.level = false;
  }
}
