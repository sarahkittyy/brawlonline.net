/**
 * What Node's fs throws for failures a port can provoke the same way, for src/node_error.rs
 * (crates/common). Windows answers (libuv's table of Win32 errors and what its fs.c decides by the
 * call):
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/node_error.golden.ts <a scratch folder> > src-tauri/crates/common/tests/golden/node_error.json
 */
import fs from "fs";
import path from "path";

import { printGolden } from "./_lines";

const root = fs.mkdtempSync(path.join(process.argv[2], "node-error-"));
const file = path.join(root, "file.txt");
fs.writeFileSync(file, "x");
const dir = path.join(root, "dir");
fs.mkdirSync(path.join(dir, "sub"), { recursive: true });
fs.writeFileSync(path.join(dir, "sub", "f"), "x");
const readOnly = path.join(root, "ro.txt");
fs.writeFileSync(readOnly, "x");
fs.chmodSync(readOnly, 0o444);
const missing = path.join(root, "nope");

function withFile(name: string, flags: string, call: (fd: number) => void): void {
  const fd = fs.openSync(name, flags);
  try {
    call(fd);
  } finally {
    fs.closeSync(fd);
  }
}

const cases: Record<string, () => unknown> = {
  readdir_file: () => fs.readdirSync(file),
  readdir_missing: () => fs.readdirSync(missing),
  readdir_bad_name: () => fs.readdirSync(path.join(root, "a?b")),
  rmdir_file: () => fs.rmdirSync(file),
  rmdir_not_empty: () => fs.rmdirSync(dir),
  rmdir_missing: () => fs.rmdirSync(missing),
  mkdir_under_file: () => fs.mkdirSync(path.join(file, "sub")),
  mkdir_bad_name: () => fs.mkdirSync(path.join(root, "a<b")),
  mkdir_existing: () => fs.mkdirSync(dir),
  mkdir_onto_file: () => fs.mkdirSync(file),
  mkdir_missing_parent: () => fs.mkdirSync(path.join(root, "no", "sub")),
  stat_under_file: () => fs.statSync(path.join(file, "child")),
  stat_missing: () => fs.statSync(missing),
  stat_missing_parent: () => fs.statSync(path.join(missing, "x")),
  stat_bad_name: () => fs.statSync(path.join(root, "a?b")),
  stat_long_name: () => fs.statSync(path.join(root, "n".repeat(300))),
  open_missing: () => fs.openSync(missing, "r"),
  open_under_file: () => fs.openSync(path.join(file, "child"), "r"),
  open_bad_name: () => fs.openSync(path.join(root, "a?b"), "r"),
  open_bad_name_w: () => fs.openSync(path.join(root, "a?b"), "w"),
  open_missing_parent_w: () => fs.openSync(path.join(missing, "x"), "w"),
  open_dir_w: () => fs.openSync(dir, "w"),
  open_wx_existing: () => fs.openSync(file, "wx"),
  open_read_only_w: () => fs.openSync(readOnly, "w"),
  open_read_only_rplus: () => fs.openSync(readOnly, "r+"),
  read_file_dir: () => fs.readFileSync(dir),
  write_file_dir: () => fs.writeFileSync(dir, "x"),
  unlink_dir: () => fs.unlinkSync(dir),
  unlink_missing: () => fs.unlinkSync(missing),
  readlink_file: () => fs.readlinkSync(file),
  readlink_missing: () => fs.readlinkSync(missing),
  rename_missing: () => fs.renameSync(missing, path.join(root, "x")),
  rename_onto_dir: () => fs.renameSync(file, dir),
  write_to_read_handle: () => withFile(file, "r", (fd) => fs.writeSync(fd, "x")),
  read_from_write_handle: () => withFile(path.join(root, "w.txt"), "w", (fd) => fs.readSync(fd, Buffer.alloc(1))),
};

const out: unknown[] = [];
for (const [name, call] of Object.entries(cases)) {
  try {
    call();
    out.push({ name, ok: true });
  } catch (err) {
    const e = err as NodeJS.ErrnoException;
    out.push({ name, code: e.code, syscall: e.syscall, message: e.message.split(root).join("<root>") });
  }
}
fs.chmodSync(readOnly, 0o666);
fs.rmSync(root, { recursive: true, force: true });
printGolden({ cases: out });
