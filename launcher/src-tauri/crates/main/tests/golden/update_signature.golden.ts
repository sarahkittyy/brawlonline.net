/**
 * Reference answers of main/update_signature.ts (and builder-util-runtime's parseDn) for
 * tests/update_signature.rs.
 *
 *   cd launcher
 *   node src-tauri/tools/golden/run.js src-tauri/crates/main/tests/golden/update_signature.golden.ts > src-tauri/crates/main/tests/golden/update_signature.json
 */
import { parseDn } from "builder-util-runtime";
import path from "path";

import { verifyUpdateSignature } from "../../../../../src/main/update_signature";

// A fixed sequence of numbers (mulberry32).
function random(seed: number) {
  let a = seed;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const SUBJECT = "CN=Sarah Ohlin, O=Sarah Ohlin, L=Stockholm, C=SE";

function dnCases() {
  const rand = random(61);
  const pick = <T>(list: T[]) => list[Math.floor(rand() * list.length)];
  const texts = [
    SUBJECT,
    "",
    " ",
    "Sarah Ohlin",
    "CN=Sarah Ohlin",
    'CN="Sarah, Ohlin", O=x',
    "CN=a\\,b,O=c",
    "CN=a\\2Cb;O=c+D=e",
    "CN = spaced  out ,  O =  two  words  ",
    "CN=a\\",
    "CN=a\\4",
    "CN=a\\zz",
    "CN=a\\ b",
    "CN=a\\-f",
    "CN=a\\0x41",
    "CN=one,CN=two",
    "=novalue",
    "CN=",
    "CN==x",
    'CN="unclosed, O=y',
    "CN=é\\😀x, O=😀",
    "E=a@b.c, CN=x + OU=y",
  ];
  const pieces = [
    "CN",
    "O",
    "C",
    "=",
    "=",
    ",",
    ";",
    "+",
    " ",
    "  ",
    '"',
    "\\",
    "a",
    "Sarah Ohlin",
    "4",
    "f",
    "x",
    "\\2C",
    "é",
    "😀",
  ];
  for (let i = 0; i < 300; i++) {
    let text = "";
    const n = 1 + Math.floor(rand() * 12);
    for (let k = 0; k < n; k++) {
      text += pick(pieces);
    }
    texts.push(text);
  }
  // As UTF-16 units: a value can end inside a character.
  const units = (text: string) => Array.from({ length: text.length }, (_, i) => text.charCodeAt(i));
  return texts.map((text) => [
    text,
    Array.from(parseDn(text).entries()).map(([key, value]) => [units(key), units(value)]),
  ]);
}

type Answer = { error?: string; stdout?: string; stderr?: string; takesMs?: number };

async function verifyCases() {
  const rand = random(67);
  const pick = <T>(list: T[]) => list[Math.floor(rand() * list.length)];
  const file = path.win32.resolve(
    "C:\\Users\\p\\AppData\\Local\\brawl-online-updater\\pending",
    "temp-Brawl-Online-Setup-0.2.26.exe",
  );
  const signed = (subject: unknown, status: unknown = 0, checked: unknown = file, more: object = {}) =>
    JSON.stringify({ Status: status, Path: checked, SignerCertificate: { Subject: subject }, ...more });
  const cases: { names: string[]; file: string; signature: Answer; test: Answer }[] = [];
  const add = (names: string[], signature: Answer, test: Answer = {}, checkedFile = file) =>
    cases.push({ names, file: checkedFile, signature, test });
  const names = [
    ["Sarah Ohlin"],
    ["CN=Sarah Ohlin, C=SE"],
    ["CN=Sarah Ohlin, C=US"],
    ["Someone", "Sarah Ohlin"],
    [],
    [""],
    ["O=Sarah Ohlin"],
    ["sarah ohlin"],
  ];
  const outputs = [
    signed(SUBJECT),
    signed("CN=Someone Else"),
    signed(SUBJECT, 2),
    signed(SUBJECT, "0"),
    signed(SUBJECT, -0),
    signed(SUBJECT, 0, "C:\\elsewhere.exe"),
    signed(SUBJECT, 0, file.toUpperCase()),
    signed(SUBJECT, 0, file.replace(/\\/g, "/")),
    signed(
      SUBJECT,
      0,
      "C:\\Users\\p\\AppData\\.\\Local\\x\\..\\brawl-online-updater\\pending\\temp-Brawl-Online-Setup-0.2.26.exe",
    ),
    signed(SUBJECT, 0, 5),
    signed(SUBJECT, 0, null),
    signed(null),
    signed(5),
    signed(""),
    signed(SUBJECT, 0, file, { StatusMessage: "Signature verified.", Other: [1, { a: null }] }),
    signed("CN=Other", 1, file, { StatusMessage: { a: [1.5, "x\n\u2028é😀", true, null], b: 1e21 } }),
    JSON.stringify({ Status: 0, Path: file }),
    JSON.stringify({ Status: 0, Path: file, SignerCertificate: null }),
    JSON.stringify({ Status: 0, Path: file, SignerCertificate: "CN=Sarah Ohlin" }),
    JSON.stringify({ Status: 0, Path: file, SignerCertificate: [{ Subject: SUBJECT }] }),
    JSON.stringify({ Status: 0 }),
    JSON.stringify({}),
    "null",
    "5",
    '"text"',
    "[]",
    "true",
    `\ufeff${signed(SUBJECT)}`,
    `${signed(SUBJECT)}\r\n`,
    `Active code page: 65001\r\n${signed(SUBJECT)}`,
    "",
    "{",
    '{"Status":0,}',
    signed(SUBJECT).slice(0, 40),
  ];
  for (const output of outputs) {
    for (const list of [names[0], names[1], pick(names)]) {
      add(list, { stdout: output });
    }
  }
  // A check that failed: PowerShell works, or does not.
  for (const signature of [
    { error: "Command failed: set ..." },
    { stderr: "some error" },
    { error: "Command failed", stderr: "both" },
    { stdout: "not json" },
    { error: "timed out", stdout: signed(SUBJECT) },
  ]) {
    add(["Sarah Ohlin"], signature);
    add(["Sarah Ohlin"], signature, { error: "spawn ETIMEDOUT" });
    add(["Sarah Ohlin"], signature, { stderr: "only stderr", stdout: "x" });
  }
  // How long it took.
  for (const takesMs of [0, 49, 50, 9999, 10000, 10001, 19449, 19450, 120000]) {
    add(["Sarah Ohlin"], { stdout: signed(SUBJECT), takesMs });
    add(["Sarah Ohlin"], { stdout: "{", takesMs }, { takesMs: 30000 });
  }
  // Quotes in the path.
  for (const other of ["C:\\it's\\set'up.exe", "C:\\a\\..\\b\\setup.exe", "C:/a/b.exe"]) {
    add(["Sarah Ohlin"], { stdout: signed(SUBJECT, 0, other) }, {}, other);
    add(["Sarah Ohlin"], { stdout: signed(SUBJECT) }, {}, other);
  }

  const realNow = Date.now;
  const results = [];
  for (const c of cases) {
    let now = 1_700_000_000_000;
    Date.now = () => now;
    const calls: unknown[] = [];
    const lines: string[] = [];
    const logger = { info: (m: string) => lines.push(`info ${m}`), warn: (m: string) => lines.push(`warn ${m}`) };
    const run = async (executable: string, args: string[], timeoutMs: number) => {
      calls.push([executable, args, timeoutMs]);
      const answer = args[args.length - 1].includes("Get-AuthenticodeSignature") ? c.signature : c.test;
      now += answer.takesMs ?? 0;
      return {
        error: answer.error === undefined ? null : new Error(answer.error),
        stdout: answer.stdout ?? "",
        stderr: answer.stderr ?? "",
      };
    };
    let outcome: unknown;
    try {
      outcome = { result: await path_win32(() => verifyUpdateSignature(c.names, c.file, logger, run)) };
    } catch (err) {
      outcome = { error: err instanceof Error ? err.message : String(err) };
    }
    results.push({ ...c, calls, lines, outcome });
  }
  Date.now = realNow;
  return results;
}

/** Runs `work` with `path` being Windows' (where the check is made), whatever computer makes the file. */
async function path_win32<T>(work: () => Promise<T>): Promise<T> {
  const normalize = path.normalize;
  path.normalize = path.win32.normalize;
  try {
    return await work();
  } finally {
    path.normalize = normalize;
  }
}

async function main() {
  const result = { dn: dnCases(), verify: await verifyCases() };
  process.stdout.write(JSON.stringify(result, null, 1));
}

void main();
