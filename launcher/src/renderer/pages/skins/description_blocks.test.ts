import { describe, expect, it } from "vitest";

import { descriptionBlocks } from "./description_blocks";

describe("descriptionBlocks", () => {
  it("keeps paragraphs, lines and lists", () => {
    expect(
      descriptionBlocks(
        "Two sets&nbsp;&amp; more:<br><br><b>Includes:</b><br><ul><li>Red <span>Team 1</span></li><li>Blue<br></li></ul><br>Enjoy!<br>~me",
      ),
    ).toEqual(["Two sets & more:", "Includes:", ["Red Team 1", "Blue"], "Enjoy!\n~me"]);
  });

  it("reads a list typed with dashes, and leaves a lone dash alone", () => {
    expect(descriptionBlocks("Colors:<br>-Gold<br>- Metal<br><br>- someone<br>-----")).toEqual([
      "Colors:",
      ["Gold", "Metal"],
      "- someone\n-----",
    ]);
  });

  it("leaves out pictures, scripts and what the author struck out", () => {
    expect(
      descriptionBlocks(
        '<h3><a href="https://x.example"><img src="x.png" onerror="alert(1)"></a></h3><script>1</script>By <del>me</del> us',
      ),
    ).toEqual(["By us"]);
    expect(descriptionBlocks("")).toEqual([]);
  });
});
