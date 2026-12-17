import { css } from "@emotion/react";

const isMac = window.launcher.bootstrap.isMac;

// Some platforms, like macOS, need to account for extra padding at the top of the window for
// the proper OS styling.
// The element also needs data-window-drag="" to drag the window: WebKit has no -webkit-app-region,
// and the launcher's bridge goes by that (src/tauri/bridge/window_drag.ts).
export const platformTitleBarStyles = (height = 15) =>
  isMac
    ? css`
        ${height > 0 ? `padding-top: ${height}px;` : ""}
        user-select: none;
        -webkit-app-region: drag;
      `
    : css``;
