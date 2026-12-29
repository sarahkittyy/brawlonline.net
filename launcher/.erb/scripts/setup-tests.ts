// Test setup file for Vitest: electron-log prints nothing during tests, and what a test rendered is unmounted after it.
import log from "electron-log";
import { afterEach } from "vitest";

// Testing Library unmounts after each test by itself only where afterEach is a global, which Vitest's isn't here.
// Left mounted, a dialog's fade timer can fire once the file's jsdom is gone ("window is not defined"), which fails the
// whole run on a slow machine though every test passed.
Object.assign(globalThis, { afterEach });

for (const transport of Object.values(log.transports)) {
  if (transport) {
    transport.level = false;
  }
}
