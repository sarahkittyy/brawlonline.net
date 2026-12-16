/**
 * One of the launcher's webpack configs (PPO_WEBPACK_CONFIG, a path) with the page's `__VERSION__` set to
 * PPO_PACKAGE_VERSION instead of release/app/package.json's (webpack.config.base.ts reads that file when
 * it is loaded). package.mjs uses it when the package's version is not that file's (--version), so the
 * page and the program name the same release, as CI's stamp-version.sh makes them.
 */
import webpack from "webpack";

const file = process.env.PPO_WEBPACK_CONFIG;
const version = process.env.PPO_PACKAGE_VERSION;
if (!file || !version) {
  throw new Error("webpack.versioned.ts needs PPO_WEBPACK_CONFIG and PPO_PACKAGE_VERSION");
}

// eslint-disable-next-line @typescript-eslint/no-var-requires, global-require, import/no-dynamic-require
const loaded = require(file);
const config: webpack.Configuration = loaded.default ?? loaded;
let replaced = 0;
config.plugins = (config.plugins ?? []).map((plugin) => {
  if (plugin instanceof webpack.DefinePlugin && "__VERSION__" in plugin.definitions) {
    replaced++;
    return new webpack.DefinePlugin({ ...plugin.definitions, __VERSION__: JSON.stringify(version) });
  }
  return plugin;
});
if (replaced !== 1) {
  throw new Error(`webpack.versioned.ts: ${file} has ${replaced} definitions of __VERSION__, not one`);
}

export default config;
