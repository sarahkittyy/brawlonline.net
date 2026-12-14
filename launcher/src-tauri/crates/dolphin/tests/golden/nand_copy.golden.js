/* eslint-disable */
// The snapshot maker's copy of the NAND (manager.ts _makeDolphinSnapshot): fs.promises.cp with
// recursive and the manager's filter (folders, and files under 64 MiB by statSync), as the
// launcher's Node does it, on a made-up NAND with links in it: a link to a file in the NAND (its
// target absolute and relative), to a folder outside it, a junction to a folder outside it, a link
// whose target is gone, a link to a file of 64 MiB, a read-only file and a read-only folder.
// Recorded for the copy: each entry (file and text, folder, or link and what readlink gives, and
// whether it reaches a folder), which are read-only, and the copy's error if it failed. Run with
// the launcher's Electron as Node, from launcher/ (making the links needs Windows' symbolic-link
// right: Developer Mode or an administrator):
//   ELECTRON_RUN_AS_NODE=1 node_modules/electron/dist/electron.exe src-tauri/crates/dolphin/tests/golden/nand_copy.golden.js > src-tauri/crates/dolphin/tests/golden/nand_copy.json
// The Rust test (tests/nand_copy.rs) makes the same NAND and copies it with the port.
const fs = require("fs");
const os = require("os");
const path = require("path");

const root = fs.mkdtempSync(path.join(os.tmpdir(), "ppo-nand-copy-"));
const nand = path.join(root, "Wii");
const outside = path.join(root, "outside");
const scrub = (text) => text.split(root).join("<tmp>");

// The NAND: what both sides make (tests/nand_copy.rs `make_nand`).
fs.mkdirSync(path.join(nand, "title", "00010000", "52534245", "data"), { recursive: true });
fs.writeFileSync(path.join(nand, "title", "00010000", "52534245", "data", "rsbe.dat"), "save");
fs.mkdirSync(path.join(nand, "shared2", "sys"), { recursive: true });
fs.writeFileSync(path.join(nand, "shared2", "sys", "SYSCONF"), "conf");
fs.writeFileSync(path.join(nand, "big.img"), "");
fs.truncateSync(path.join(nand, "big.img"), 64 * 1024 * 1024);
fs.writeFileSync(path.join(nand, "readonly.bin"), "ro");
fs.chmodSync(path.join(nand, "readonly.bin"), 0o444);
fs.mkdirSync(path.join(nand, "rofolder"));
fs.writeFileSync(path.join(nand, "rofolder", "in.txt"), "in");
fs.chmodSync(path.join(nand, "rofolder"), 0o555);
fs.mkdirSync(path.join(outside, "sd"), { recursive: true });
fs.writeFileSync(path.join(outside, "sd", "card.txt"), "card");
fs.symlinkSync(path.join(nand, "shared2", "sys", "SYSCONF"), path.join(nand, "conf-absolute"), "file");
fs.symlinkSync(path.join("shared2", "sys", "SYSCONF"), path.join(nand, "conf-relative"), "file");
fs.symlinkSync(path.join("..", "shared2"), path.join(nand, "title", "shared-relative"), "dir");
fs.symlinkSync(path.join(outside, "sd"), path.join(nand, "sd-link"), "dir");
fs.symlinkSync(path.join(outside, "sd"), path.join(nand, "sd-junction"), "junction");
fs.symlinkSync(path.join(outside, "gone.txt"), path.join(nand, "dangling"), "file");
fs.symlinkSync(path.join(nand, "big.img"), path.join(nand, "big-link"), "file");

/** Every entry under `dir`, by name. */
function listing(dir, prefix = "") {
  const out = [];
  for (const name of fs.readdirSync(dir).sort()) {
    const p = path.join(dir, name);
    const st = fs.lstatSync(p);
    const readOnly = !(st.mode & 0o200);
    if (st.isSymbolicLink()) {
      let reaches = "nothing";
      try {
        reaches = fs.statSync(p).isDirectory() ? "folder" : "file";
      } catch {}
      out.push({ name: prefix + name, link: scrub(fs.readlinkSync(p)), reaches, readOnly });
    } else if (st.isDirectory()) {
      out.push({ name: prefix + name, folder: true, readOnly });
      out.push(...listing(p, `${prefix}${name}/`));
    } else {
      out.push({ name: prefix + name, size: st.size, text: st.size < 100 ? fs.readFileSync(p, "latin1") : null, readOnly });
    }
  }
  return out;
}

async function copy(dest) {
  // manager.ts _makeDolphinSnapshot, as it is there.
  await fs.promises.cp(nand, dest, {
    recursive: true,
    filter: (src) => {
      try {
        return fs.statSync(src).isDirectory() || fs.statSync(src).size < 64 * 1024 * 1024;
      } catch {
        return false;
      }
    },
  });
}

async function main() {
  const cases = [];
  for (const name of ["User", "User again"]) {
    const user = path.join(root, name);
    fs.mkdirSync(path.join(user, "Config"), { recursive: true });
    const dest = path.join(user, "Wii");
    let error = null;
    try {
      await copy(dest);
    } catch (err) {
      error = { text: scrub(String(err)), code: err.code ?? null };
    }
    cases.push({ dest: scrub(dest), error, files: fs.existsSync(dest) ? listing(dest) : null });
  }
  // A NAND that is not there: the filter leaves it out, nothing is copied.
  const missing = path.join(root, "User missing", "Wii");
  fs.mkdirSync(path.dirname(missing), { recursive: true });
  fs.renameSync(nand, path.join(root, "Wii moved"));
  let error = null;
  try {
    await copy(missing);
  } catch (err) {
    error = { text: scrub(String(err)), code: err.code ?? null };
  }
  cases.push({ dest: scrub(missing), error, files: fs.existsSync(missing) ? listing(missing) : null });
  for (const folder of [path.join(root, "Wii moved"), path.join(root, "User", "Wii"), path.join(root, "User again", "Wii")]) {
    for (const [name, mode] of [
      ["rofolder", 0o777],
      ["readonly.bin", 0o666],
    ]) {
      if (fs.existsSync(path.join(folder, name))) {
        fs.chmodSync(path.join(folder, name), mode);
      }
    }
  }
  process.stdout.write(`${JSON.stringify({ source: listing(path.join(root, "Wii moved")), cases }, null, 1)}\n`);
  fs.rmSync(root, { recursive: true, force: true });
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
