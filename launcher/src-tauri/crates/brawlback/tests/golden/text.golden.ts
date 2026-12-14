/**
 * What ini_text.ts, qt_geometry.ts and transition_page.ts make of many inputs: ini files with CRLF, LF and lone
 * CR line ends, odd headers (spaces, brackets inside, a CR inside), keys of other cases, non-ASCII text, and
 * QSettings byte arrays with every escape (long hex and octal runs, an escape at the end, quoted values).
 *
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawlback/tests/golden/text.golden.ts > src-tauri/crates/brawlback/tests/golden/text.json
 */
import {
  readIniSection,
  readIniValue,
  setIniSection,
  setIniValues,
} from "../../../../../src/dolphin/brawlback/ini_text";
import {
  ourGameGeometry,
  qtGeometryRect,
  readQtGeometry,
  writeQtGeometry,
} from "../../../../../src/dolphin/brawlback/qt_geometry";
import {
  transitionHtml,
  transitionOpponents,
  transitionPhaseText,
} from "../../../../../src/dolphin/brawlback/transition_page";

const inis = [
  "",
  "\n",
  "\r\n",
  "[Core]\nSIDevice0 = 12\n",
  "[Core]\r\nSIDevice0 = 12\r\nSIDevice1=6\r\n\r\n[Display]\r\nRenderToMain = True\r\n",
  "[core]\nsidevice0=1\n[CORE]\nSIDevice0 = 2\n",
  "  [ Core ]  \nKey = a = b\n=nokey\nKey\n",
  "[Core]\rKey = lone cr\n[Other]\nKey = x",
  "[a]b]\nk = 1\n[c\rd]\nk = 2\n",
  "no header = 1\n[Core]\n",
  "[Ünïcödé]\nKÉY = välue\n[Core]\n  Indented = yes  \n\n\n",
  "[GCPad1]\nDevice = XInput/0/Gamepad\nButtons/A = `Button A`\n[GCPad2]\nDevice = DInput/0/Keyboard Mouse\n",
  "[Core]\nSIDevice0 = 12",
  "\u2028[Core]\u2028\nKey\u00a0=\u00a0nbsp\u00a0\n",
  "[]\nk=1\n[",
];
const sections = ["Core", "core", "Display", "GCPad2", " Core ", "Ünïcödé", "a]b", "", "Missing", "Other"];
const keys = ["SIDevice0", "sidevice1", "Key", "KÉY", "Indented", "", "RenderToMain", "Device", "k", "no header"];

const iniCases = inis.map((ini) => ({
  ini,
  values: sections.map((section) => keys.map((key) => readIniValue(ini, section, key))),
  sections: sections.map((section) => readIniSection(ini, section)),
  setSection: sections.map((section) => [
    setIniSection(ini, section, ["A = 1", "B = 2"]),
    setIniSection(ini, section, []),
    setIniSection(ini, section, null),
  ]),
  setValues: [
    setIniValues(ini, { Core: { SIDevice0: "6", SIDevice1: "0" } }),
    setIniValues(ini, { core: { sidevice0: "x" }, Display: { RenderToMain: "False" } }),
    setIniValues(ini, { Missing: { Key: "v" }, Core: { Key: "w", Indented: "no" } }),
    setIniValues(ini, { "a]b": { k: "9" }, Other: { Key: "y" } }),
    setIniValues(ini, {}),
  ],
}));

const MAIN =
  "@ByteArray(\\x1\\xd9\\xd0\\xcb\\0\\x3\\0\\0\\0\\0\\x3\\xc0\\0\\0\\x1\\xad\\0\\0\\x6\\xdf\\0\\0\\x4#\\0\\0\\x3\\xc0\\0\\0\\x1\\xcc\\0\\0\\x6\\xdf\\0\\0\\x4#\\0\\0\\0\\0\\0\\0\\0\\0\\n\\0\\0\\0\\x3\\xc0\\0\\0\\x1\\xcc\\0\\0\\x6\\xdf\\0\\0\\x4#)";
const head = "\\x1\\xd9\\xd0\\xcb\\0\\x3\\0\\0" + "\\0".repeat(16);
const geometries = [
  MAIN,
  `"${MAIN}"`,
  `  ${MAIN}  `,
  '"',
  '""',
  "@ByteArray()",
  "@ByteArray(",
  `@ByteArray(${head}\\0\\0\\0\\x10\\0\\0\\0\\x20\\0\\0\\0\\x5f\\0\\0\\0\\x7f)`,
  `@ByteArray(${head}\\377\\377\\377\\377\\0\\0\\0\\0\\0\\0\\0\\x10\\0\\0\\0\\x10)`,
  `@ByteArray(${head}\\x123456789abcdef01\\0\\0\\0\\0\\0\\0\\0\\x10\\0\\0\\0\\x10\\0\\0)`,
  `@ByteArray(${head}\\x1234567890abcdef0123456789\\0\\0\\0\\0\\0\\0\\x10\\0\\0\\0\\x10\\0\\0\\0)`,
  `@ByteArray(${head}\\x${"f".repeat(300)}\\0\\0\\0\\0\\0\\0\\x10\\0\\0\\0\\x10\\0\\0\\0)`,
  `@ByteArray(${head}\\1234567012345670123456\\0\\0\\0\\0\\0\\0\\x10\\0\\0\\0\\x10\\0\\0\\0)`,
  `@ByteArray(${head}\\a\\b\\f\\n\\r\\t\\v\\q\\\\\\"\\0\\0\\0\\x10\\0\\0\\0\\x10\\0\\0\\0\\0)`,
  `@ByteArray(${head}é€\\0\\0\\0\\x10\\0\\0\\0\\x10\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\\\`,
  `@ByteArray(${head}\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\x10\\0\\0\\0\\x10\\)`,
  `@ByteArray(${head}\\x\\0\\0\\0\\0\\0\\0\\0\\0\\0\\0\\x10\\0\\0\\0\\x10)`,
  `@ByteArray(\\x2\\xd9\\xd0\\xcb${"\\0".repeat(36)})`,
  `@ByteArray(${head}\\x80\\0\\0\\0\\x7f\\xff\\xff\\xff\\x7f\\xff\\xff\\xff\\x80\\0\\0\\0)`,
];
const qtInis = [
  "",
  `[MainWindow]\r\ngeometry=${MAIN}\r\n[renderwidget]\r\n geometry=x\r\ngeometry=${geometries[8]}\r\n`,
  "[renderwidget]\nfloating=false\n",
  "[renderwidget]\n[mainwindow]\ngeometry=a\n",
  "  [RenderWidget]  \ngeometry=one\ngeometry=two\n",
];
const qtCases = {
  rects: geometries.map((raw) => ({ raw, rect: qtGeometryRect(raw) })),
  reads: qtInis.map((ini) => ["mainwindow", "renderwidget", "RENDERWIDGET", "x"].map((s) => readQtGeometry(ini, s))),
  writes: qtInis.map((ini) => ["mainwindow", "renderwidget", "New"].map((s) => writeQtGeometry(ini, s, MAIN))),
  ours: qtInis.flatMap((qt) =>
    ["", "[Display]\nRenderToMain = TRUE\n", "[display]\nrendertomain=false\n"].map((dolphin) =>
      ourGameGeometry(qt, dolphin),
    ),
  ),
};

const phases = ["closing", "starting", "connecting", "synchronizing", "playing"] as const;
const pageCases = [
  { opponents: [], phase: "closing" as const, color: undefined },
  { opponents: ["Zigs"], phase: "connecting" as const, color: "#ABCDEF" },
  { opponents: ["A & B", "<C>", "'D'", '"E"'], phase: "playing" as const, color: "#abcdeg" },
  { opponents: ["Ünï", "ＢＯｔａｇ"], phase: "synchronizing" as const, color: "#123456\n" },
].map((c) => ({ ...c, html: transitionHtml(c, c.color), opponentsText: transitionOpponents(c) }));

// eslint-disable-next-line no-console
console.log(
  JSON.stringify(
    { sections, keys, iniCases, geometries, qtInis, qtCases, phases: phases.map(transitionPhaseText), pageCases },
    null,
    1,
  ),
);
