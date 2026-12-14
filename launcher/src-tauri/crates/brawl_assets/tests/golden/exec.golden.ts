/**
 * What the original's DiscIsoSource (sources.ts) says when its own `defaultExec` (`execFile`) runs a program that does
 * not start, fails, or prints more than its 16 MiB: `read("a.pac")` with `dolphinToolPath` a text file, a folder, a
 * batch file, names with no extension, Windows' own programs that print and fail (or succeed), and findstr printing a
 * 20 MiB disc's lines. Windows only (the programs are Windows'; made on Windows 11, en-US). The scratch folder's path is
 * `<dir>`. findstr's lines name the disc by its path, so a text that is a start and then one line over and over, cut
 * at some point, is written as the start, the line and the length after the start (the same on any machine); any
 * other text longer than 400 characters as its length, SHA-256, start and end.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/brawl_assets/tests/golden/exec.golden.ts > src-tauri/crates/brawl_assets/tests/golden/exec.json
 */
import fs from "fs";
import os from "os";
import path from "path";

import { DiscIsoSource } from "../../../../../src/brawl_assets/sources";
import { emit, sha256 } from "./lib";

const SYSTEM32 = "C:\\Windows\\System32";

function shown(text: string): unknown {
  if (text.length <= 400) {
    return text;
  }
  return {
    length: text.length,
    sha256: sha256(Buffer.from(text, "utf8")),
    start: text.slice(0, 200),
    end: text.slice(-200),
  };
}

async function main() {
  const dir = await fs.promises.mkdtemp(path.join(os.tmpdir(), "exec-golden-"));
  const mask = (s: string) => s.split(dir).join("<dir>");
  const repeated = (text: string, start: string, line: string) => {
    if (!text.startsWith(start)) {
      return null;
    }
    const body = text.slice(start.length);
    const whole = Math.floor(body.length / line.length);
    return body === line.repeat(whole) + line.slice(0, body.length - whole * line.length)
      ? { start, line: mask(line), length: body.length }
      : null;
  };
  await fs.promises.writeFile(path.join(dir, "disc.iso"), "a disc\r\n");
  const line = "extract this line of the disc\r\n";
  await fs.promises.writeFile(path.join(dir, "big.iso"), line.repeat(Math.ceil((20 * 1024 * 1024) / line.length)));
  await fs.promises.writeFile(path.join(dir, "tool.txt"), "not a program\r\n");
  await fs.promises.writeFile(path.join(dir, "tool"), "not a program either\r\n");
  await fs.promises.writeFile(path.join(dir, "tool.bat"), "@echo off\r\necho from a batch file\r\nexit /b 3\r\n");
  await fs.promises.mkdir(path.join(dir, "a folder"));
  await fs.promises.writeFile(path.join(dir, "pair"), "not a program\r\n");
  await fs.promises.writeFile(path.join(dir, "pair.exe"), "not a program\r\n");

  const cases: [string, string, string][] = [
    ["a text file", "<dir>\\tool.txt", "disc.iso"],
    ["a file with no extension", "<dir>\\tool", "disc.iso"],
    ["a folder", "<dir>\\a folder", "disc.iso"],
    ["a batch file", "<dir>\\tool.bat", "disc.iso"],
    ["a name with no extension beside the same name with .exe", "<dir>\\pair", "disc.iso"],
    ["fails, printing to stderr", `${SYSTEM32}\\where.exe`, "disc.iso"],
    ["fails, printing to stdout", `${SYSTEM32}\\tzutil.exe`, "disc.iso"],
    ["succeeds, printing", `${SYSTEM32}\\attrib.exe`, "disc.iso"],
    ["prints more than 16 MiB", `${SYSTEM32}\\findstr.exe`, "big.iso"],
  ];
  const out: unknown[] = [];
  for (const [what, tool, iso] of cases) {
    const dolphinToolPath = tool.replace("<dir>", dir);
    let result: unknown;
    try {
      const src = await DiscIsoSource.open({
        isoPath: path.join(dir, iso),
        dolphinToolPath,
        tmpDir: path.join(dir, "tmp"),
      });
      try {
        const data = await src.read("a.pac");
        result = { ok: data ? data.length : null };
      } catch (e: any) {
        const message = String(e?.message);
        const start = "DolphinTool failed to extract /a.pac: ";
        result = {
          error: repeated(message, start, `${path.join(dir, iso)}:${line}`) ?? shown(mask(message)),
        };
      }
      await src.close();
    } catch (e: any) {
      result = { openError: shown(mask(String(e?.message))) };
    }
    out.push({ fn: "discIsoRead", what, tool, iso, out: result });
  }
  await fs.promises.rm(dir, { recursive: true, force: true });
  emit(out);
}

main().catch((e) => {
  // eslint-disable-next-line no-console
  console.error(e);
  process.exit(1);
});
