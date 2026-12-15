// What an earlier launcher's snapshot makers left behind, cleared once at the start (manager.startSnapshotMakers),
// before this launcher runs a maker of its own. Until maker_process.ts, a maker the launcher was running when it quit
// ran on unseen, and on Linux and macOS EmissaryRecomp v0.7.18 and earlier (launchers 0.2.42 and 0.2.43, which ran
// them there before the `switchSnapshots` check) never stopped by itself: one ran for days and wrote 56 GiB into its
// console.log (board card, 2026-12-15). Such a process runs until the PC restarts, and while it runs the space of a
// log it holds is not freed even when the file is deleted, so it is ended first, then the oversized logs go.
//
// A leftover maker is a process whose program or command line is in one of the makers' own folders
// (`<netplay>/snapshot-maker`: Dolphin's `-u` folder; `<emissary-recomp>/snapshot-maker`: the recomp's linked
// program), which nothing else runs from. Linux reads /proc, macOS `ps`. Windows is left out: there the launcher's
// end of a maker always worked (TerminateProcess) and every maker release stops itself once its snapshot is kept.

import { execFile } from "child_process";
import fs from "fs";
import path from "path";

/** A log file bigger than this in a makers' or EmissaryRecomp's Logs folder is deleted at the start. */
export const LEFTOVER_LOG_BYTES = 256 * 1024 * 1024;

/** A file written to this recently in the player's own folders may be a running game's: left alone. */
const RECENT_WRITE_MS = 60_000;

export type ProcessInfo = { pid: number; command: string };

/** The processes of this user that can be read: pid and program plus arguments (Linux, macOS). */
export async function listProcesses(platform: NodeJS.Platform = process.platform): Promise<ProcessInfo[]> {
  if (platform === "linux") {
    const out: ProcessInfo[] = [];
    const pids = (await fs.promises.readdir("/proc").catch(() => [] as string[])).filter((n) => /^\d+$/.test(n));
    for (const name of pids) {
      const pid = Number(name);
      const exe = await fs.promises.readlink(`/proc/${name}/exe`).catch(() => "");
      const args = await fs.promises
        .readFile(`/proc/${name}/cmdline`)
        .then((b) => b.toString("utf8").split("\0").join(" "))
        .catch(() => "");
      // The program (also when its file was replaced since: " (deleted)"), then argv, which starts with it.
      const program = exe.replace(/ \(deleted\)$/, "");
      const command = args.startsWith(program) ? args : `${program} ${args}`.trim();
      if (command) {
        out.push({ pid, command });
      }
    }
    return out;
  }
  if (platform === "darwin") {
    const stdout = await new Promise<string>((resolve) => {
      execFile("/bin/ps", ["-axww", "-o", "pid=,command="], { maxBuffer: 16 * 1024 * 1024 }, (err, text) =>
        resolve(err ? "" : text),
      );
    });
    return parsePs(stdout);
  }
  return [];
}

/** `ps -o pid=,command=` output as processes. */
export function parsePs(stdout: string): ProcessInfo[] {
  const out: ProcessInfo[] = [];
  for (const line of stdout.split("\n")) {
    const m = line.match(/^\s*(\d+)\s+(.*)$/);
    if (m) {
      out.push({ pid: Number(m[1]), command: m[2] });
    }
  }
  return out;
}

/** The processes run from one of `folders` (a maker's), never this one. */
export function leftoverMakers(processes: ProcessInfo[], folders: string[], self = process.pid): ProcessInfo[] {
  const marks = folders.map((f) => path.resolve(f) + path.sep);
  return processes.filter((p) => p.pid !== self && marks.some((m) => p.command.includes(m)));
}

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/** Kills the leftover makers run from `folders` and waits (up to 3 s) for them to be gone. How many there were. */
export async function endLeftoverMakers(
  folders: string[],
  log: (message: string) => void,
  list: () => Promise<ProcessInfo[]> = () => listProcesses(),
): Promise<number> {
  const found = leftoverMakers(await list(), folders);
  for (const p of found) {
    log(`A game switch snapshot maker an earlier launcher left running (pid ${p.pid}): killed (${p.command.trim()})`);
    try {
      process.kill(p.pid, "SIGKILL");
    } catch {
      // (gone meanwhile)
    }
  }
  for (let i = 0; i < 30 && found.some((p) => alive(p.pid)); i++) {
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return found.length;
}

/**
 * Deletes the log files over `limit` bytes in each Logs folder of `roots` and its run folders (one level down).
 * `own`: the player's own folders, where a file written in the last minute is left (a game may be running).
 * The bytes freed.
 */
export async function deleteOversizedLogs(
  roots: { folder: string; own: boolean }[],
  log: (message: string) => void,
  limit = LEFTOVER_LOG_BYTES,
  now = Date.now(),
): Promise<number> {
  let freed = 0;
  const consider = async (file: string, own: boolean) => {
    const st = await fs.promises.stat(file).catch(() => null);
    if (!st || !st.isFile() || st.size <= limit || (own && now - st.mtimeMs < RECENT_WRITE_MS)) {
      return;
    }
    try {
      await fs.promises.rm(file, { force: true });
      freed += st.size;
      log(`Deleted ${file} (${(st.size / 1024 ** 3).toFixed(1)} GB): a log far past its size`);
    } catch (err) {
      log(`Could not delete ${file}: ${err instanceof Error ? err.message : String(err)}`);
    }
  };
  for (const { folder, own } of roots) {
    for (const entry of await fs.promises.readdir(folder, { withFileTypes: true }).catch(() => [])) {
      const at = path.join(folder, entry.name);
      if (entry.isDirectory()) {
        for (const name of await fs.promises.readdir(at).catch(() => [] as string[])) {
          await consider(path.join(at, name), own);
        }
      } else {
        await consider(at, own);
      }
    }
  }
  return freed;
}
