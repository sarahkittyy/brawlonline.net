// Writes the files probes/game_asset.js asks for into a launcher's asset cache:
//   node fixtures.mjs <userData folder>...      (the cache is <userData>/game-assets/theme)
import fs from "node:fs";
import path from "node:path";

const png = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAEklEQVR42mP8z8DwnwEIGGEMAB0BAgF0KZcGAAAAAElFTkSuQmCC",
  "base64",
);
// Half a second of a 440 Hz tone, 16-bit mono PCM at 8 kHz: what sounds/*.wav are, in small.
function wav() {
  const rate = 8000;
  const samples = rate / 2;
  const data = Buffer.alloc(samples * 2);
  for (let i = 0; i < samples; i++) {
    data.writeInt16LE(Math.round(Math.sin((2 * Math.PI * 440 * i) / rate) * 8000), i * 2);
  }
  const header = Buffer.alloc(44);
  header.write("RIFF", 0);
  header.writeUInt32LE(36 + data.length, 4);
  header.write("WAVEfmt ", 8);
  header.writeUInt32LE(16, 16);
  header.writeUInt16LE(1, 20);
  header.writeUInt16LE(1, 22);
  header.writeUInt32LE(rate, 24);
  header.writeUInt32LE(rate * 2, 28);
  header.writeUInt16LE(2, 32);
  header.writeUInt16LE(16, 34);
  header.write("data", 36);
  header.writeUInt32LE(data.length, 40);
  return Buffer.concat([header, data]);
}
// Any TrueType font of the system's stands in for the game's.
const font = ["C:/Windows/Fonts/arial.ttf", "/System/Library/Fonts/Supplemental/Arial.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"].find((f) => fs.existsSync(f));

for (const userData of process.argv.slice(2)) {
  const folder = path.join(userData, "game-assets", "theme", "parity probe");
  fs.mkdirSync(folder, { recursive: true });
  fs.writeFileSync(path.join(folder, "dot.png"), png);
  fs.writeFileSync(path.join(folder, "tone.wav"), wav());
  fs.writeFileSync(path.join(folder, "list.json"), JSON.stringify({ name: "ポケモン", n: 1 }));
  fs.writeFileSync(path.join(folder, "data.bin"), Buffer.from([0, 1, 2, 3, 255]));
  if (font) {
    fs.copyFileSync(font, path.join(folder, "face.ttf"));
  }
  console.log(folder);
}
