// Every game of a real store, downloaded by the launcher's own code over HTTP and compared with what the store's
// catalog says of it (the card's root by DolphinTool, as rooms compare cards). Not part of the unit run: it needs a
// published store (tools/games/games.py publish, then `games.py serve`) and downloads gigabytes. A game with its
// makers' downloads in the catalog (`games.py source`) comes from those, as a player's would; the log says which.
//
//   GAMES_STORE_E2E=http://127.0.0.1:8787/catalog.json   the catalog
//   GAMES_E2E_DIR=E:\brawl-online-testing\play-anything\installed   where the games go (kept, to boot them after)
//   GAMES_E2E_DOLPHIN_TOOL=...\DolphinTool.exe            for the cards' roots
//   GAMES_E2E_ONLY=rex,minus                              some games only
import { execFile } from "child_process";
import { createHash } from "crypto";
import { mkdir, readFile, stat } from "fs/promises";
import path from "path";
import { promisify } from "util";
import { describe, expect, it } from "vitest";

import { Games } from "./games";
import { gameDownloadBytes } from "./types";

const catalogUrl = process.env.GAMES_STORE_E2E;
const dir = process.env.GAMES_E2E_DIR;
const tool = process.env.GAMES_E2E_DOLPHIN_TOOL;
const only = process.env.GAMES_E2E_ONLY?.split(",").filter(Boolean);

describe.skipIf(!catalogUrl || !dir)("a real store", () => {
  it(
    "gives every game whole",
    async () => {
      const root = path.join(dir!, "games");
      await mkdir(root, { recursive: true });
      const lines: string[] = [];
      const games = new Games({ root: () => root, catalogUrl: catalogUrl!, log: (m) => lines.push(m) });
      const state = await games.state({ refresh: true });
      expect(state.catalog).toBe("ready");
      expect(state.games.length).toBeGreaterThan(0);
      for (const entry of state.games) {
        const game = entry.game;
        if (only && !only.includes(game.id)) {
          continue;
        }
        const started = Date.now();
        await games.install(game.id);
        const installed = (await games.installed()).find((g) => g.id === game.id)!;
        expect(installed.release).toBe(game.release);
        expect((await stat(installed.sdPath)).size).toBe(game.card.bytes);
        if (game.launcher) {
          const launcher = await readFile(installed.launcherPath!);
          expect(createHash("sha256").update(launcher).digest("hex")).toBe(game.launcher.sha256);
        } else {
          // A mod that is only an SD card (docs/design/sd-only-mods.md): its codes, no launcher file.
          expect(installed.launcherPath).toBeNull();
          expect(installed.cardCodes).toEqual(game.cardCodes);
        }
        let rootLine = "root not checked";
        if (tool && game.card.root) {
          const { stdout } = await promisify(execFile)(tool, [
            "sdhash",
            "-i",
            installed.sdPath,
            "-u",
            path.join(dir!, "sdhash"),
          ]);
          const got = stdout.trim().split(/\r?\n/).pop();
          expect(got).toBe(game.card.root);
          rootLine = `root ${got}`;
        }
        // A second install has nothing to fetch.
        await games.install(game.id);
        // eslint-disable-next-line no-console
        console.log(
          `${game.name} ${game.release}: ${(gameDownloadBytes(game) / 1e9).toFixed(2)} GB in ${Math.round(
            (Date.now() - started) / 1000,
          )} s, ${rootLine}\n  ${lines.filter((l) => l.startsWith(game.name)).join("\n  ")}`,
        );
      }
    },
    4 * 60 * 60 * 1000,
  );
});
