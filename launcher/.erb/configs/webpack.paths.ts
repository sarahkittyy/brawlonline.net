/* eslint-disable @typescript-eslint/no-var-requires */
const path = require("path");

const rootPath = path.join(__dirname, "../..");

const srcPath = path.join(rootPath, "src");
const srcRendererPath = path.join(srcPath, "renderer");

const releasePath = path.join(rootPath, "release");
const appPath = path.join(releasePath, "app");

// The built page (renderer) and its bridge (tauri), where the app reads them in a development run.
const distPath = path.join(appPath, "dist");
const distRendererPath = path.join(distPath, "renderer");

export default {
  rootPath,
  srcPath,
  srcRendererPath,
  releasePath,
  appPath,
  distPath,
  distRendererPath,
};
