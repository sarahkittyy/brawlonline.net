// Tests read the built page (the i18n files beside renderer.js): it has to be built first.
import chalk from "chalk";
import fs from "fs";
import path from "path";

import webpackPaths from "../configs/webpack.paths";

const rendererPath = path.join(webpackPaths.distRendererPath, "renderer.js");

if (!fs.existsSync(rendererPath)) {
  throw new Error(chalk.whiteBright.bgRed.bold('The page is not built yet. Build it by running "npm run build"'));
}
