/**
 * common/test_mode.ts readTestMode, for src/test_mode.rs:
 *   node src-tauri/tools/golden/run.js src-tauri/crates/common/tests/golden/test_mode.golden.ts > src-tauri/crates/common/tests/golden/test_mode.json
 */
import { readTestMode } from "@common/test_mode";

import { outcome, printGolden } from "./_lines";

const sha = "0123456789abcdef".repeat(4);
const release = (over: Record<string, unknown>) =>
  JSON.stringify({ version: "test", url: "http://127.0.0.1:8123/p.zip", size: 1234, sha256: sha, ...over });

const envs: Record<string, string>[] = [
  {},
  {
    PPO_USER_DATA_DIR: " D:/scratch/a ",
    PPO_REMOTE_DEBUGGING_PORT: "9301",
    PPO_HARNESS_PORT: "50001",
    PPO_DOLPHIN_EXTRA_ARGS: '["-v", "D3D11"]',
  },
  { PPO_TEST_MODE: "1" },
  { PPO_TEST_MODE: " 1 " },
  { PPO_TEST_MODE: "0" },
  { PPO_TEST_MODE: "true" },
  { PPO_TEST_MODE: "1", PPO_HARNESS_PORT: "abc" },
  { PPO_USER_DATA_DIR: "" },
  { PPO_USER_DATA_DIR: "   " },
  { PPO_USER_DATA_DIR: "\ufeff E:\\profile é 日本 \u00a0" },
  { PPO_USER_DATA_DIR: "\u0085x\u0085" },
  ...[
    "1",
    "0",
    "65535",
    "65536",
    "00080",
    "0000000000000000000080",
    "80 ",
    " 80",
    "8 0",
    "+80",
    "-80",
    "80.0",
    "8e1",
    "0x50",
    "",
    "abc",
    "٣",
    "１２",
    "99999999999999999999",
    "9".repeat(400),
    'a"b\\c\n',
  ].flatMap((v) => [{ PPO_HARNESS_PORT: v }, { PPO_REMOTE_DEBUGGING_PORT: v }]),
  ...[
    "[]",
    '["a"]',
    '["a", "b c", "é😀"]',
    "[1]",
    '["a", null]',
    "-v D3D11",
    '"-v"',
    "{}",
    "null",
    "[",
    '[["a"]]',
    ' ["x"] ',
    '["a",]',
  ].map((v) => ({ PPO_DOLPHIN_EXTRA_ARGS: v })),
  ...[
    release({}),
    release({ size: 0 }),
    release({ size: -1 }),
    release({ size: 1.5 }),
    release({ size: "1234" }),
    release({ size: 1e3 }),
    release({ sha256: sha.toUpperCase() }),
    release({ sha256: sha.slice(1) }),
    release({ sha256: `${sha}0` }),
    release({ version: 1 }),
    release({ url: null }),
    release({ extra: true }),
    '{"version":"v","url":"u","size":12.0,"sha256":"' + sha + '"}',
    "{}",
    "[]",
    "null",
    "0",
    '"text"',
    "not json",
    ` ${release({})} `,
  ].map((v) => ({ PPO_PPLUS_RELEASE: v })),
  { PPO_HARNESS_PORT: "abc", PPO_DOLPHIN_EXTRA_ARGS: "nope", PPO_PPLUS_RELEASE: "nope" },
  { PPO_HARNESS_PORT: "abc", PPO_REMOTE_DEBUGGING_PORT: "def" },
];

printGolden({
  readTestMode: envs.flatMap((env) =>
    [false, true].map((isPackaged) => ({ env, isPackaged, out: outcome(() => readTestMode(env, isPackaged)) })),
  ),
});
