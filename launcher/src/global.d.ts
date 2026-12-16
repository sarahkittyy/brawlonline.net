import type { API } from "./main/preload";

declare global {
  interface Window {
    /** The launcher's API (main/preload.ts), which the bridge puts on the page's window. */
    launcher: API;
  }
}
