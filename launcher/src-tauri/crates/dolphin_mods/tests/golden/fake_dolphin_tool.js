// A stand-in for DolphinTool's sdhash and sdcompare in sd_listing's golden test (sd_listing.golden.ts and
// sd_listing.rs). It runs as `node <sdhash|sdcompare> ...` with NODE_OPTIONS="--require <this file>", and exits
// before Node looks for the module named by the subcommand. The card argument (-i) names what it does.
const fs = require("fs");
const path = require("path");

const args = process.argv.slice(2);
const command = path.basename(process.argv[1] || "");
const arg = (flag) => args[args.indexOf(flag) + 1];
const out = (text) => fs.writeSync(1, text);
const err = (text) => fs.writeSync(2, text);
const mode = arg("-i");
const listing = arg("-l");
// The arguments with the scratch file named the same in every run.
const shown = [command, ...args].map((a) => (a === listing ? "<file>" : a));

if (command === "sdhash") {
  if (mode === "root") {
    fs.writeFileSync(listing, Buffer.from("listing é\u0000ÿ" + shown.join(" "), "utf8"));
    out("  ABCDEF" + "0123456789".repeat(5) + "abcdef12\r\n");
  } else if (mode === "nolisting") {
    out("a".repeat(64));
  } else if (mode === "badroot") {
    out("  no root here: " + "x".repeat(100) + "\n");
  } else if (mode === "shortroot") {
    out("a".repeat(63) + "g\n");
  } else if (mode === "fail-err") {
    out("some output");
    err("  " + "e".repeat(150) + " éé " + "f".repeat(100) + "\n");
    process.exit(3);
  } else if (mode === "fail-out") {
    out("  only out \n");
    err("   \n");
    process.exit(4);
  } else {
    process.exit(5);
  }
  process.exit(0);
}
if (command === "sdcompare") {
  const bytes = fs.readFileSync(listing);
  if (mode === "answer") {
    out(JSON.stringify({ bytes: bytes.length, files: 2, filesKnown: bytes[0] !== 0, names: shown }) + "\n");
  } else if (mode === "many") {
    out(
      JSON.stringify({ bytes: 5, files: 80, names: Array.from({ length: 80 }, (_, i) => (i % 7 === 0 ? i : `f${i}`)) }),
    );
  } else if (mode === "zero") {
    out('{"bytes":0,"files":0,"names":[]}');
  } else if (mode === "junk") {
    out("  not json " + "j".repeat(100));
  } else {
    err("Error: the listing is of another card\n");
    process.exit(1);
  }
  process.exit(0);
}
