import { createHash } from "crypto";
import { nativeImage, net } from "electron";
import { readdir, readFile, rename, rm, writeFile } from "fs/promises";
import path from "path";
import { fileURLToPath } from "url";
import { fileExists } from "utils/file_exists";

export type { SearchGameLook } from "./types";

/** The folder in the game's Online folder the search games' pictures are kept in. */
export const SEARCH_GAME_ART_FOLDER = "search-games-art";

const ART_TIMEOUT_MS = 8000;
/** The banner is about a third of the screen high: a picture this high stays sharp up to 4K. */
const ART_MAX_HEIGHT = 480;
const ART_MAX_WIDTH = 960;

async function artBytes(url: string): Promise<Buffer> {
  if (url.startsWith("file:")) {
    return readFile(fileURLToPath(url));
  }
  const response = await net.fetch(url, { signal: AbortSignal.timeout(ART_TIMEOUT_MS) });
  if (!response.ok) {
    throw new Error(`HTTP ${response.status}`);
  }
  return Buffer.from(await response.arrayBuffer());
}

/**
 * The picture at `url` as a PNG the game reads (core's SearchGames `art`), in `dir`: `<id>-<hash>.png`, so a new
 * picture is a new file (the game keeps the pictures it has drawn by file). The game's older ones are removed. Null
 * when it can't be read.
 */
export async function keepSearchGameArt(url: string, dir: string, id: string): Promise<string | null> {
  let image = nativeImage.createFromBuffer(await artBytes(url));
  if (image.isEmpty()) {
    return null;
  }
  const { width, height } = image.getSize();
  const scale = Math.min(1, ART_MAX_HEIGHT / height, ART_MAX_WIDTH / width);
  if (scale < 1) {
    image = image.resize({
      width: Math.max(1, Math.round(width * scale)),
      height: Math.max(1, Math.round(height * scale)),
      quality: "best",
    });
  }
  const png = image.toPNG();
  const name = id.replace(/[^A-Za-z0-9._-]/g, "_");
  const file = path.join(dir, `${name}-${createHash("sha256").update(png).digest("hex").slice(0, 12)}.png`);
  if (!(await fileExists(file))) {
    const tmp = `${file}.tmp`;
    await writeFile(tmp, png);
    await rename(tmp, file);
  }
  const mine = /^(.*)-[0-9a-f]{12}\.png$/;
  for (const other of await readdir(dir).catch(() => [] as string[])) {
    if (mine.exec(other)?.[1] === name && path.join(dir, other) !== file) {
      await rm(path.join(dir, other), { force: true }).catch(() => undefined);
    }
  }
  return file;
}
