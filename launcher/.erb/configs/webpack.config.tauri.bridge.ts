/**
 * The Tauri launcher's page bridge (src/tauri/bridge): the preload script built for the page itself,
 * one file the Rust side puts in front of the page's scripts.
 */
import { EsbuildPlugin } from "esbuild-loader";
import path from "path";
import type webpack from "webpack";
import { merge } from "webpack-merge";

import baseConfig from "./webpack.config.base";
import webpackPaths from "./webpack.paths";

const bridgePath = path.join(webpackPaths.srcPath, "tauri", "bridge");

const configuration: webpack.Configuration = {
  mode: "production",
  target: "web",
  devtool: false,
  entry: { bridge: path.join(bridgePath, "index.ts") },
  output: {
    path: path.join(webpackPaths.distPath, "tauri"),
    filename: "[name].js",
    library: { type: "var", name: "__ppoBridge" },
    iife: true,
  },
  resolve: {
    alias: {
      electron$: path.join(bridgePath, "electron.ts"),
      "electron-log$": path.join(bridgePath, "electron_log.ts"),
      "fs-extra$": path.join(bridgePath, "fs_extra.ts"),
      path$: path.join(bridgePath, "path.ts"),
    },
    // Anything else of Node's that the preload came to import fails the build: it has to be given a stand-in.
    // crypto: utils/ipc.ts hashes payloads with it in the main process's half only.
    fallback: { crypto: false },
  },
  optimization: {
    minimizer: [new EsbuildPlugin({ target: "es2022" })],
  },
};

const merged = merge(baseConfig, configuration);
// The base config keeps the main process's native modules out of the bundle; the page has none.
merged.externals = [];

export default merged;
