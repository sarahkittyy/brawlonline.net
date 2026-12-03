import { describe, expect, it } from "vitest";

import { ourGameGeometry, qtGeometryRect, readQtGeometry, writeQtGeometry } from "./qt_geometry";

// Our Dolphin's own Qt.ini, as QSettings wrote it: the main window at 960,460, 800 by 600.
const MAIN =
  "@ByteArray(\\x1\\xd9\\xd0\\xcb\\0\\x3\\0\\0\\0\\0\\x3\\xc0\\0\\0\\x1\\xad\\0\\0\\x6\\xdf\\0\\0\\x4#\\0\\0\\x3\\xc0\\0\\0\\x1\\xcc\\0\\0\\x6\\xdf\\0\\0\\x4#\\0\\0\\0\\0\\0\\0\\0\\0\\n\\0\\0\\0\\x3\\xc0\\0\\0\\x1\\xcc\\0\\0\\x6\\xdf\\0\\0\\x4#)";
const QT_INI = [
  "[memorywidget]",
  "inputcombo=1",
  '"geometry=not this one"',
  "[mainwindow]",
  "state=@ByteArray(\\0\\0)",
  `geometry=${MAIN}`,
  "[renderwidget]",
  "geometry=@ByteArray(\\x1\\xd9\\xd0\\xcb\\0\\x3\\0\\0\\0\\0\\0\\0\\xff\\xff\\xff\\xf8\\0\\0\\t\\xff\\0\\0\\x5w\\0\\0\\x4\\x9e\\0\\0\\x2\\x8e\\0\\0\\a\\xe\\0\\0\\x4m\\0\\0\\0\\0\\x2\\0\\0\\0\\n\\0\\0\\0\\0\\0\\0\\0\\0\\x17\\0\\0\\t\\xff\\0\\0\\x5w)",
  "",
].join("\r\n");

describe("a Dolphin window's kept geometry", () => {
  it("is read as the file has it, by section", () => {
    expect(readQtGeometry(QT_INI, "mainwindow")).toBe(MAIN);
    expect(readQtGeometry(QT_INI, "MainWindow")).toBe(MAIN);
    expect(readQtGeometry(QT_INI, "netplaydialog")).toBeNull();
    expect(readQtGeometry("", "mainwindow")).toBeNull();
  });

  it("says where the window is: its normal rectangle", () => {
    expect(qtGeometryRect(MAIN)).toEqual({ x: 960, y: 460, width: 800, height: 600 });
    // The render window's: a letter after an escape is a byte of its own ("\x5w" is 5, then "w").
    expect(qtGeometryRect(readQtGeometry(QT_INI, "renderwidget")!)).toEqual({
      x: 1182,
      y: 654,
      width: 625,
      height: 480,
    });
    // Quoted, as QSettings writes a value with a character it quotes for.
    expect(qtGeometryRect(`"${MAIN}"`)).toEqual({ x: 960, y: 460, width: 800, height: 600 });
    for (const not of ["", "1", "@ByteArray(\\x1\\x2)", "@ByteArray(" + "\\0".repeat(48) + ")"]) {
      expect(qtGeometryRect(not)).toBeNull();
    }
  });

  it("is given to another Dolphin's window, the rest of its file kept", () => {
    const theirs = "[memorywidget]\ninputcombo=1\n[renderwidget]\nfloating=false\ngeometry=old\n[other]\na=1\n";
    expect(writeQtGeometry(theirs, "renderwidget", MAIN)).toBe(
      `[memorywidget]\ninputcombo=1\n[renderwidget]\nfloating=false\ngeometry=${MAIN}\n[other]\na=1\n`,
    );
    expect(writeQtGeometry("[renderwidget]\nfloating=false\n", "renderwidget", MAIN)).toBe(
      `[renderwidget]\ngeometry=${MAIN}\nfloating=false\n`,
    );
    expect(writeQtGeometry("", "renderwidget", MAIN)).toBe(`[renderwidget]\ngeometry=${MAIN}\n`);
    expect(readQtGeometry(writeQtGeometry(QT_INI, "renderwidget", MAIN), "renderwidget")).toBe(MAIN);
  });

  it("of our game is the render window's, the main window's only when the game renders to it", () => {
    // Bug report #442: the main window (the game list) kept on a second screen sent Brawlback's
    // Dolphin there, fullscreen, while our game played on the first.
    const render = readQtGeometry(QT_INI, "renderwidget");
    expect(ourGameGeometry(QT_INI, "")).toBe(render);
    expect(ourGameGeometry(QT_INI, "[Display]\nFullscreen = True\nRenderToMain = False\n")).toBe(render);
    expect(ourGameGeometry(QT_INI, "[Display]\r\nRenderToMain = True\r\n")).toBe(MAIN);
    // None kept (or one without a size): nothing to hand over, not the main window's.
    const noRender = QT_INI.replace(/\[renderwidget\]\r\ngeometry=[^\r]*/, "[renderwidget]\r\ngeometry=@ByteArray()");
    expect(noRender).not.toBe(QT_INI);
    expect(ourGameGeometry(noRender, "")).toBeNull();
    expect(ourGameGeometry(`[mainwindow]\ngeometry=${MAIN}\n`, "")).toBeNull();
    expect(ourGameGeometry("", "")).toBeNull();
  });
});
