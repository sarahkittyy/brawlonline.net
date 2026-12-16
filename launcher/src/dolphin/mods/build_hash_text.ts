// A build's hash as text and its SHA-256, without Node's modules: the renderer's room list tells a room's mod by its
// hash (renderer/pages/home/mods/game_items.ts), and dolphin_mods' build_hash.rs hashes builds with the same function.
import { sha256 } from "@noble/hashes/sha2";
import { bytesToHex, utf8ToBytes } from "@noble/hashes/utils";

import type { ModBuildParts } from "./types";

export const BUILD_HASH_PREFIX = "brawl-mods-build-v4\n";

/** A codeset on the build's card as its hash names it (`parts.codes`, docs/design/sd-only-mods.md). */
export function cardCodesPart(codes: { gct: string; config: string | null }): string {
  return `${codes.gct}|${codes.config ?? "-"}`;
}

/** Combines the parts' hashes (hex, or null for a part the build does not have). */
export function combineBuildHash(parts: ModBuildParts): string {
  // The card's codeset (dolphin_mods' card_codes.rs) only when the build boots with one, so every other build keeps its hash.
  const text = `${BUILD_HASH_PREFIX}disc:${parts.disc}\nlauncher:${parts.launcher ?? "-"}\nsd:${
    parts.sd ? "card" : "-"
  }\n${parts.codes ? `codes:${parts.codes}\n` : ""}`;
  return bytesToHex(sha256(utf8ToBytes(text)));
}
