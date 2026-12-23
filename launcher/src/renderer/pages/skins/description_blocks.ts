/** A paragraph (its lines apart by "\n"), or a list's items. */
export type DescriptionBlock = string | string[];

type Line = { text: string; item: boolean };

const SKIPPED = new Set(["DEL", "S", "STRIKE", "STYLE", "SCRIPT", "NOSCRIPT", "TEMPLATE", "TITLE", "IFRAME", "OBJECT"]);
const OWN_LINE = new Set(["DIV", "P", "UL", "OL", "LI", "BLOCKQUOTE", "PRE", "TABLE", "TR", "HR", "FOOTER"]);
const HEADING = /^H[1-6]$/;
/** A list typed by hand: "- Gold", "-Gold", "* Gold". (Not a line of dashes.) */
const BULLET = /^[-–•*·]\s*(?=[^\s\-–•*·])/;

const linesOf = (html: string): Line[] => {
  const lines: Line[] = [];
  let text = "";
  let item = false;
  const end = () => {
    lines.push({ text: text.replace(/\s+/g, " ").trim(), item });
    text = "";
    item = false;
  };
  const endStarted = () => text.trim() && end();
  const walk = (node: Node) => {
    if (node.nodeType === Node.TEXT_NODE) {
      text += node.nodeValue ?? "";
      return;
    }
    const tag = node.nodeName;
    if (SKIPPED.has(tag)) {
      return;
    }
    if (tag === "BR") {
      end();
      return;
    }
    const own = OWN_LINE.has(tag) || HEADING.test(tag);
    if (own) {
      endStarted();
      item = tag === "LI";
    }
    node.childNodes.forEach(walk);
    if (own) {
      endStarted();
      item = false;
      if (tag === "P" || tag === "HR" || HEADING.test(tag)) {
        end();
      }
    }
  };
  // (A document of its own: nothing in it loads or runs.)
  walk(new DOMParser().parseFromString(html, "text/html").body);
  endStarted();
  return lines;
};

/** The text of a description in GameBanana's HTML, as paragraphs and lists. */
export const descriptionBlocks = (html: string): DescriptionBlock[] => {
  const lines = linesOf(html);
  const typed = (at: number) => BULLET.test(lines[at]?.text ?? "");
  const blocks: DescriptionBlock[] = [];
  // Whether the next line goes on the last block.
  let open = false;
  lines.forEach(({ text, item }, i) => {
    if (!text) {
      open = false;
      return;
    }
    // (One line that starts with a dash is a signature or a note, not a list.)
    const listed = item || (typed(i) && (typed(i - 1) || typed(i + 1)));
    const line = listed ? text.replace(BULLET, "") : text;
    const last = blocks[blocks.length - 1];
    if (open && listed && Array.isArray(last)) {
      last.push(line);
    } else if (open && !listed && typeof last === "string") {
      blocks[blocks.length - 1] = `${last}\n${line}`;
    } else {
      blocks.push(listed ? [line] : line);
    }
    open = true;
  });
  return blocks;
};
