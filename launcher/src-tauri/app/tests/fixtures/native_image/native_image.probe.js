/* eslint-disable */
/**
 * What Electron 34's `nativeImage` makes of each picture in inputs/ when search_game_art.ts keeps
 * it as a search game's banner: whether it is empty, its size, the size it is scaled to, and the
 * PNG `toPNG()` writes (saved in electron/). src/host/art.rs's test reads expected.json and these PNGs.
 *
 *   electron.exe native_image.probe.js <fixtures folder>
 */
const { app, nativeImage } = require("electron");
const fs = require("fs");
const path = require("path");

const ART_MAX_HEIGHT = 480;
const ART_MAX_WIDTH = 960;

app.disableHardwareAcceleration();
app.whenReady().then(() => {
  const root = process.argv[2];
  const inputs = path.join(root, "inputs");
  const outDir = path.join(root, "electron");
  fs.rmSync(outDir, { recursive: true, force: true });
  fs.mkdirSync(outDir);
  const results = [];
  for (const name of fs.readdirSync(inputs).sort()) {
    const bytes = fs.readFileSync(path.join(inputs, name));
    let image = nativeImage.createFromBuffer(bytes);
    const result = { name, empty: image.isEmpty() };
    if (!result.empty) {
      const { width, height } = image.getSize();
      result.size = [width, height];
      const scale = Math.min(1, ART_MAX_HEIGHT / height, ART_MAX_WIDTH / width);
      if (scale < 1) {
        image = image.resize({
          width: Math.max(1, Math.round(width * scale)),
          height: Math.max(1, Math.round(height * scale)),
          quality: "best",
        });
        result.resized = [image.getSize().width, image.getSize().height];
      }
      const png = image.toPNG();
      result.pngBytes = png.length;
      fs.writeFileSync(path.join(outDir, `${name}.png`), png);
    }
    results.push(result);
  }
  fs.writeFileSync(path.join(root, "expected.json"), JSON.stringify(results, null, 2) + "\n");
  app.exit(0);
});
