import { parseDn } from "builder-util-runtime";
import { execFile } from "child_process";
import path from "path";

/**
 * electron-updater's check that a downloaded Windows installer is signed by us (its
 * windowsExecutableCodeSignatureVerifier: the same PowerShell command, the same verdicts), with
 * longer waits and without blocking the launcher.
 *
 * electron-updater gives Get-AuthenticodeSignature 20 s, and when that fails it tests PowerShell
 * with a synchronous `ConvertTo-Json test` of up to 10 s, which blocks the launcher's main process
 * for that long. On a PC where PowerShell got slow (bug report #434, ONYX#210, Windows 11 26300:
 * 2 s per update in November, 19 s, 3 s and more than 20 s on 2026-12-02) the first attempt failed
 * the download (the 105 MB installer downloaded again) and a later one froze the launcher for 10 s
 * at 100% after 20 s with no change. The player closed it and opened it again.
 */

/** How long Get-AuthenticodeSignature gets (electron-updater: 20 s). */
export const SIGNATURE_TIMEOUT_MS = 2 * 60 * 1000;
/** How long the PowerShell test after a failed check gets (electron-updater: 10 s, blocking). */
export const POWERSHELL_TEST_TIMEOUT_MS = 30 * 1000;

type Logger = { info: (message: string) => void; warn: (message: string) => void };

/** Runs a command in cmd (shell: true), as electron-updater does: resolves with stdout and stderr. */
export type ShellRunner = (
  executable: string,
  args: string[],
  timeoutMs: number,
) => Promise<{ error: Error | null; stdout: string; stderr: string }>;

const runInShell: ShellRunner = (executable, args, timeoutMs) =>
  new Promise((resolve) => {
    execFile(executable, args, { shell: true, timeout: timeoutMs }, (error, stdout, stderr) =>
      resolve({ error, stdout: String(stdout), stderr: String(stderr) }),
    );
  });

/** electron-updater's PowerShell call (PSModulePath reset and chcp 65001 for its own bug reports). */
function powerShell(command: string): [string, string[]] {
  return [
    `set "PSModulePath=" & chcp 65001 >NUL & powershell.exe`,
    ["-NoProfile", "-NonInteractive", "-InputFormat", "None", "-Command", command],
  ];
}

/**
 * null when `file` is signed by one of `publisherNames` (a CN, or a whole DN), or when PowerShell
 * cannot run the check at all (electron-updater lets the update through then); else why not. Rejects
 * when the check failed though PowerShell works: the download is then tried again.
 */
export async function verifyUpdateSignature(
  publisherNames: string[],
  file: string,
  logger: Logger,
  run: ShellRunner = runInShell,
): Promise<string | null> {
  // Quotes doubled: the path goes into a single-quoted PowerShell string.
  const quoted = file.replace(/'/g, "''");
  logger.info(`Verifying signature ${quoted}`);
  const started = Date.now();
  const check = await run(
    ...powerShell(`"Get-AuthenticodeSignature -LiteralPath '${quoted}' | ConvertTo-Json -Compress"`),
    SIGNATURE_TIMEOUT_MS,
  );
  const seconds = ((Date.now() - started) / 1000).toFixed(1);

  let data: any;
  let failure: Error | undefined;
  if (check.error || check.stderr) {
    failure = check.error ?? new Error(`Cannot execute Get-AuthenticodeSignature, stderr: ${check.stderr}`);
  } else {
    try {
      data = JSON.parse(check.stdout);
    } catch (err) {
      failure = err instanceof Error ? err : new Error(String(err));
    }
  }
  if (failure) {
    logger.warn(`The update's signature check failed after ${seconds} s: ${failure.message}`);
    const test = await run(...powerShell("ConvertTo-Json test"), POWERSHELL_TEST_TIMEOUT_MS);
    if (test.error) {
      logger.warn(
        `PowerShell does not run (${test.error.message}): the update is not checked for its signature, as electron-updater does`,
      );
      return null;
    }
    throw failure;
  }
  if (Date.now() - started > 10 * 1000) {
    logger.warn(`The update's signature check took ${seconds} s`);
  }

  if (data.Status === 0) {
    if (typeof data.Path === "string" && path.normalize(data.Path) !== path.normalize(file)) {
      throw new Error(`LiteralPath of ${path.normalize(data.Path)} is different than ${path.normalize(file)}`);
    }
    const subject = parseDn(data.SignerCertificate?.Subject ?? "");
    for (const name of publisherNames) {
      const dn = parseDn(name);
      const match = dn.size
        ? Array.from(dn.keys()).every((key) => dn.get(key) === subject.get(key))
        : name === subject.get("CN");
      if (match) {
        return null;
      }
    }
  }
  const shown = { Status: data.Status, StatusMessage: data.StatusMessage, Subject: data.SignerCertificate?.Subject };
  const result = `publisherNames: ${publisherNames.join(" | ")}, raw info: ${JSON.stringify(shown)}`;
  logger.warn(`Sign verification failed, installer signed with incorrect certificate: ${result}`);
  return result;
}
