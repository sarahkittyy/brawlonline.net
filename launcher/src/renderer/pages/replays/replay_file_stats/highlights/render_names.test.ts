import type { HighlightPlayer, ReplayHighlight } from "@replays/highlights/types";
import { act, renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { resetGameCharacterIcons, useEnsureGameCharacterIcons } from "@/lib/utils";
import { useGameAssets } from "@/styles/game_theme";

import { clipVideoName, comboVideoName, highlightPlayers } from "./render_names";

const player = (port: number, displayName: string, characterId: number): HighlightPlayer => ({
  port,
  displayName,
  connectCode: "",
  characterId,
  costume: 0,
  teamId: null,
});

const row = (forms?: ReplayHighlight["forms"]): ReplayHighlight => ({
  kind: "highlight",
  attackerPort: 1,
  victimPort: 2,
  firstHitFrame: 100,
  startFrame: 10,
  endFrame: 250,
  kill: false,
  forms,
  score: 1,
});

describe("highlight players", () => {
  // Zelda (0x0e) vs Lucas (0x1b).
  const players = new Map([
    [1, player(1, "amy", 0x0e)],
    [2, player(2, "t3o7", 0x1b)],
  ]);

  it("shows a Zelda who was Sheik in the string as Sheik (bug report #323)", () => {
    const shown = highlightPlayers(players, row([{ port: 1, characterId: 0x0f }]));
    expect(shown.get(1)?.characterId).toBe(0x0f);
    expect(shown.get(2)).toBe(players.get(2));
    // The game's own list is untouched.
    expect(players.get(1)?.characterId).toBe(0x0e);
    expect(highlightPlayers(players, row())).toBe(players);
  });

  it("names a rendered highlight after the form", () => {
    const file = "2026-11-21 2010 game.brep";
    expect(clipVideoName(row([{ port: 1, characterId: 0x0f }]), players, file)).toBe(
      "2026-11-21 2010 amy (Sheik) vs t3o7 (Lucas)",
    );
    expect(clipVideoName(row(), players, file)).toBe("2026-11-21 2010 amy (Zelda) vs t3o7 (Lucas)");
  });

  it("uses extracted mod character names in clip and combo filenames", async () => {
    resetGameCharacterIcons();
    const prevElectron = window.electron;
    window.electron = {
      ...prevElectron,
      gameAssets: {
        ...(prevElectron?.gameAssets ?? ({} as never)),
        gameCharacterIcons: vi.fn(async (id: string) =>
          id === "rex-raturdays-1.2.0"
            ? {
                "79": { file: "games/rex-raturdays-1.2.0/characters/79.png", name: "Cloud" },
                "154": { file: "games/rex-raturdays-1.2.0/characters/154.png", name: "Excitebike" },
              }
            : null,
        ),
      },
    };
    const modPlayers = new Map([
      [1, player(1, "amy", 79)],
      [2, player(2, "t3o7", 154)],
    ]);
    const file = "2026-11-21 2010 game.brep";
    try {
      // Without the mod's card cached, mod-only slots omit the character name rather than mislabeling them.
      expect(clipVideoName(row(), modPlayers, file, "rex-raturdays-1.2.0")).toBe("2026-11-21 2010 amy vs t3o7");

      useGameAssets.setState({
        state: { manifest: { extractedAt: "2026-12-09T00:00:00Z", stocks: {} } } as never,
      });
      renderHook(() => useEnsureGameCharacterIcons("rex-raturdays-1.2.0"));
      await act(async () => {
        await Promise.resolve();
      });

      expect(clipVideoName(row(), modPlayers, file, "rex-raturdays-1.2.0")).toBe(
        "2026-11-21 2010 amy (Cloud) vs t3o7 (Excitebike)",
      );
      expect(comboVideoName([...modPlayers.values()], 3, file, "rex-raturdays-1.2.0")).toBe(
        "2026-11-21 2010 amy (Cloud) vs t3o7 (Excitebike) - combo movie (3)",
      );
    } finally {
      window.electron = prevElectron;
      useGameAssets.setState({ state: null });
      resetGameCharacterIcons();
    }
  });
});
