import path from "path";
import { describe, expect, it, vi } from "vitest";

import type { ShellRunner } from "./update_signature";
import { POWERSHELL_TEST_TIMEOUT_MS, SIGNATURE_TIMEOUT_MS, verifyUpdateSignature } from "./update_signature";

const FILE = path.resolve("pending", "temp-Brawl-Online-Setup-0.2.26.exe");
const SUBJECT = "CN=Sarah Ohlin, O=Sarah Ohlin, L=Stockholm, C=SE";

/** A runner answering Get-AuthenticodeSignature with `signature` and the PowerShell test with `test`. */
function runner(
  signature: { error?: Error; stdout?: string; stderr?: string },
  test: { error?: Error } = {},
): ShellRunner & { calls: { command: string; timeoutMs: number }[] } {
  const calls: { command: string; timeoutMs: number }[] = [];
  const run = vi.fn(async (_executable: string, args: string[], timeoutMs: number) => {
    const command = args[args.length - 1];
    calls.push({ command, timeoutMs });
    const answer = command.includes("Get-AuthenticodeSignature") ? signature : test;
    return { error: answer.error ?? null, stdout: (answer as any).stdout ?? "", stderr: (answer as any).stderr ?? "" };
  });
  return Object.assign(run, { calls });
}

function signed(subject: string, status = 0, file = FILE) {
  return { stdout: JSON.stringify({ Status: status, Path: file, SignerCertificate: { Subject: subject } }) };
}

const logger = { info: vi.fn(), warn: vi.fn() };

describe("verifyUpdateSignature", () => {
  it("accepts our signature by CN, with electron-updater's command and a longer wait", async () => {
    const run = runner(signed(SUBJECT));
    await expect(verifyUpdateSignature(["Sarah Ohlin"], FILE, logger, run)).resolves.toBeNull();
    expect(run.calls).toEqual([
      {
        command: `"Get-AuthenticodeSignature -LiteralPath '${FILE}' | ConvertTo-Json -Compress"`,
        timeoutMs: SIGNATURE_TIMEOUT_MS,
      },
    ]);
    expect(SIGNATURE_TIMEOUT_MS).toBeGreaterThan(20 * 1000);
  });

  it("accepts a whole DN that matches, refuses one that does not", async () => {
    await expect(
      verifyUpdateSignature(["CN=Sarah Ohlin, C=SE"], FILE, logger, runner(signed(SUBJECT))),
    ).resolves.toBeNull();
    await expect(
      verifyUpdateSignature(["CN=Sarah Ohlin, C=US"], FILE, logger, runner(signed(SUBJECT))),
    ).resolves.toMatch(/^publisherNames: CN=Sarah Ohlin, C=US, raw info: /);
  });

  it("refuses another signer, and a signature that is not valid", async () => {
    await expect(
      verifyUpdateSignature(["Sarah Ohlin"], FILE, logger, runner(signed("CN=Someone Else"))),
    ).resolves.toContain("Someone Else");
    await expect(verifyUpdateSignature(["Sarah Ohlin"], FILE, logger, runner(signed(SUBJECT, 2)))).resolves.toContain(
      '"Status":2',
    );
  });

  it("fails when PowerShell checked another file", async () => {
    const run = runner(signed(SUBJECT, 0, path.resolve("elsewhere.exe")));
    await expect(verifyUpdateSignature(["Sarah Ohlin"], FILE, logger, run)).rejects.toThrow(/is different than/);
  });

  it("fails a check that failed while PowerShell works (the download is tried again)", async () => {
    const run = runner({ error: new Error("Command failed") });
    await expect(verifyUpdateSignature(["Sarah Ohlin"], FILE, logger, run)).rejects.toThrow("Command failed");
    expect(run.calls[1]).toEqual({ command: "ConvertTo-Json test", timeoutMs: POWERSHELL_TEST_TIMEOUT_MS });

    await expect(
      verifyUpdateSignature(["Sarah Ohlin"], FILE, logger, runner({ stderr: "some error" })),
    ).rejects.toThrow(/stderr: some error/);
  });

  it("lets the update through when PowerShell does not run, as electron-updater does", async () => {
    const run = runner({ error: new Error("timed out") }, { error: new Error("spawn ETIMEDOUT") });
    await expect(verifyUpdateSignature(["Sarah Ohlin"], FILE, logger, run)).resolves.toBeNull();
  });

  it("doubles single quotes in the path", async () => {
    const file = path.resolve("it's", "setup.exe");
    const run = runner(signed(SUBJECT, 0, file));
    await expect(verifyUpdateSignature(["Sarah Ohlin"], file, logger, run)).resolves.toBeNull();
    expect(run.calls[0].command).toContain(`'${file.replace(/'/g, "''")}'`);
  });
});
