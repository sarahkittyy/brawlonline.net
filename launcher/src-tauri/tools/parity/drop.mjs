// Files from the disk dropped on both launchers' pages (through the debugging port, which drops
// them as the system would), and what each page is given: the drag events, the Files, and where on
// the disk `window.electron.utils.getFilePath` says each is.
//
//   node drop.mjs <file>...
//
// Ports as parity.mjs. (drag.mjs does a drop with the real mouse.)
import { connect } from "./cdp.mjs";

const files = process.argv.slice(2);
const ports = {
  electron: Number(process.env.PARITY_ELECTRON_PORT || 9334),
  tauri: Number(process.env.PARITY_TAURI_PORT || 9333),
};
const answers = {};
for (const [shell, port] of Object.entries(ports)) {
  const page = await connect(port);
  await page.evaluate(`(() => {
    window.__ppoDrop = { events: [] };
    const note = (e) => window.__ppoDrop.events.at(-1) !== e.type && window.__ppoDrop.events.push(e.type);
    addEventListener("dragenter", note, { capture: true });
    addEventListener("dragover", (e) => { e.preventDefault(); note(e); }, { capture: true });
    addEventListener("drop", (e) => {
      e.preventDefault();
      note(e);
      const start = performance.now();
      // Asked twice: the second answer is the first's.
      window.__ppoDrop.files = [...e.dataTransfer.files].map((f) => [f.name, f.size, f.type, window.electron.utils.getFilePath(f), window.electron.utils.getFilePath(f)]);
      window.__ppoDrop.types = [...e.dataTransfer.types];
      window.__ppoDrop.answeredAtOnce = performance.now() - start < 500;
    }, { capture: true, once: true });
    const ask = (value) => { try { return window.electron.utils.getFilePath(value); } catch (e) { return "threw " + e.message; } };
    // Not from the disk, and not a File.
    window.__ppoDrop.made = [ask(new File(["x"], "made.txt")), ask({}), ask(new Blob(["x"]))];
    return 1;
  })()`);
  const data = { items: [], files, dragOperationsMask: 1 };
  for (const type of ["dragEnter", "dragOver", "drop"]) {
    await page.send("Input.dispatchDragEvent", { type, x: 600, y: 400, data });
  }
  await new Promise((resolve) => setTimeout(resolve, 800));
  answers[shell] = JSON.stringify(await page.evaluate("window.__ppoDrop"));
  page.close();
}
if (answers.electron === answers.tauri) {
  console.log(`same      ${answers.tauri}`);
} else {
  console.log(`DIFFERENT\n   electron ${answers.electron}\n   tauri    ${answers.tauri}`);
  process.exitCode = 1;
}
