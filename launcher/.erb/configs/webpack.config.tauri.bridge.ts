/**
 * Build config for the page's bridge (src/tauri/bridge): the page's API and its line to the app, one
 * file (dist/tauri/bridge.js) that the app puts in front of the page's scripts.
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
  optimization: {
    minimizer: [new EsbuildPlugin({ target: "es2022" })],
  },
};

export default merge(baseConfig, configuration);
