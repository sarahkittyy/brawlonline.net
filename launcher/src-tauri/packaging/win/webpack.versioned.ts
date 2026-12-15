/**
 * One of the launcher's webpack configs (PPO_WEBPACK_CONFIG, a path) with the package's version
 * (PPO_PACKAGE_VERSION) in place of release\app\package.json's: the page's `__VERSION__`
 * (webpack.config.base.ts reads that file when it is loaded) and the file itself where the page's
 * code imports it (common/constants.ts `appVersion`, the version the page gives the backend), which
 * becomes PPO_PACKAGE_JSON, a copy with the version changed. package.mjs uses it when the package's
 * version is not that file's: a local build takes the bundled Dolphin's version (or --version), so
 * the page, the program and the Dolphin it carries all name the same release, as CI's
 * stamp-version.sh makes them.
 */
import webpack from "webpack";

const file = process.env.PPO_WEBPACK_CONFIG;
const version = process.env.PPO_PACKAGE_VERSION;
const packageJson = process.env.PPO_PACKAGE_JSON;
if (!file || !version || !packageJson) {
  throw new Error("webpack.versioned.ts needs PPO_WEBPACK_CONFIG, PPO_PACKAGE_VERSION and PPO_PACKAGE_JSON");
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
config.plugins.push(
  new webpack.NormalModuleReplacementPlugin(/(^|[\\/])release[\\/]app[\\/]package\.json$/, (resource) => {
    resource.request = packageJson;
  }),
);

export default config;
