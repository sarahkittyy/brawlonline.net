/* eslint-disable */
// Writes node_path.js: Node's lib/path.js as it is inside the launcher's Electron, with the few
// things it takes from Node's internals put in front. Run again when Electron's Node changes:
//   ELECTRON_RUN_AS_NODE=1 node_modules/electron/dist/electron.exe src/tauri/bridge/vendor_node_path.js
const fs = require("fs");
const path = require("path");

const source = process.binding("natives").path;
const strict = "'use strict';";
const start = source.indexOf(strict);
const license = source.slice(0, start);
let body = source.slice(start + strict.length);

const cutFrom = body.indexOf("const {\n");
const cutTo = body.indexOf("function isPathSeparator");
const exportsLine = "module.exports = platformIsWin32 ? win32 : posix;";
if (cutFrom < 0 || cutTo < 0 || !body.includes(exportsLine)) {
  throw new Error("lib/path.js is laid out differently in this Node: adapt this script");
}
const internals = body.slice(cutFrom, cutTo);
body = body.slice(0, cutFrom) + body.slice(cutTo);
body = body.replace(exportsLine, "module.exports.win32 = win32;\nmodule.exports.posix = posix;");

const primordials = [...internals.matchAll(/^\s+((?:Array|Function|String)Prototype\w+),$/gm)].map((m) => m[1]);
const uncurried = primordials
  .map((name) => {
    const [, type, method] = /^(Array|Function|String)Prototype(\w+)$/.exec(name);
    return `const ${name} = uncurry(${type}.prototype.${method[0].toLowerCase()}${method.slice(1)});`;
  })
  .join("\n");

const prelude = `/* eslint-disable */
// Node's own path module: lib/path.js of Node ${process.versions.node}, the one inside Electron ${process.versions.electron}.
// For the page's bridge in the Tauri launcher: window.electron.path.join and utils.isSubdirectory ran
// in Electron's preload with Node's path, and give the same answers from this copy.
// Written by vendor_node_path.js; only the lines between the two marks are not Node's.
//
${license}
'use strict';

// ---- not Node's: what lib/path.js takes from Node's internals ----
const uncurry = (fn) => (self, ...args) => fn.apply(self, args);
${uncurried}
const CHAR_UPPERCASE_A = 65;
const CHAR_LOWERCASE_A = 97;
const CHAR_UPPERCASE_Z = 90;
const CHAR_LOWERCASE_Z = 122;
const CHAR_DOT = 46;
const CHAR_FORWARD_SLASH = 47;
const CHAR_BACKWARD_SLASH = 92;
const CHAR_COLON = 58;
const CHAR_QUESTION_MARK = 63;
// lib/internal/errors.js ERR_INVALID_ARG_TYPE, for the kinds of value a path can wrongly be.
function received(value) {
  if (value == null) return " Received " + value;
  if (typeof value === "function") return " Received function " + value.name;
  if (typeof value === "object") {
    if (value.constructor && value.constructor.name) return " Received an instance of " + value.constructor.name;
    return " Received " + JSON.stringify(value);
  }
  let inspected = typeof value === "string" ? "'" + value + "'" : typeof value === "bigint" ? value + "n" : String(value);
  if (inspected.length > 28) inspected = inspected.slice(0, 25) + "...";
  return " Received type " + typeof value + " (" + inspected + ")";
}
function invalidArgType(name, expected, value) {
  const error = new TypeError('The "' + name + '" argument must be of type ' + expected + "." + received(value));
  error.code = "ERR_INVALID_ARG_TYPE";
  return error;
}
function validateString(value, name) {
  if (typeof value !== "string") throw invalidArgType(name, "string", value);
}
function validateObject(value, name) {
  if (value === null || typeof value !== "object") throw invalidArgType(name, "object", value);
}
// The launcher's working folder and Windows' per-drive folders (resolve() of a relative path): the bridge sets them.
const process = { platform: "win32", cwd: () => "/", env: {} };
module.exports.setProcess = (platform, cwd, env) => {
  process.platform = platform;
  process.cwd = () => cwd;
  process.env = env || {};
};
const platformIsWin32 = false; // read by glob() alone, which the bridge does not have
const platformIsOSX = false;
function emitExperimentalWarning() {}
const lazyMinimatch = () => {
  throw new Error("path.matchesGlob is not in the bridge");
};
// ---- Node's lib/path.js from here ----
`;

fs.writeFileSync(path.join(__dirname, "node_path.js"), prelude + body);
