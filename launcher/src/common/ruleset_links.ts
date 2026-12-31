/**
 * Ruleset links in text (`https://brawlonline.net/r/<code>`, docs/rulesets-protocol.md §4): chat lines and
 * notifications show them as the ruleset's name (components/ruleset_link), and the ruleset menu's box takes one in
 * place of a code.
 */

import { BASE_DOMAIN } from "@common/product";
import { parseRulesetCode } from "@common/rulesets";

/** The website's (with or without https:// and www.), or a local server's (a staging stage's own links). */
const HOST = `(?:www\\.)?${BASE_DOMAIN.replace(/\./g, "\\.")}|(?:localhost|\\d{1,3}(?:\\.\\d{1,3}){3})(?::\\d{1,5})?`;
/** After the code: the end of the link's word, a slash, or a query that says nothing to us. */
const LINK = `(?:https?:\\/\\/)?(?:${HOST})\\/r\\/([a-z]{6})(?![\\p{L}\\p{N}_-])(?:\\/(?!\\S))?(?:[?#][\\w=&%.-]*\\w)?`;

/** A piece of a text: plain, or a link to the ruleset `code`. */
export type RulesetSegment = { text: string; code?: string };

/** Cuts a text into its ruleset links and what is around them. */
export function splitRulesetLinks(text: string): RulesetSegment[] {
  const out: RulesetSegment[] = [];
  let at = 0;
  for (const m of text.matchAll(new RegExp(LINK, "giu"))) {
    const start = m.index ?? 0;
    const code = parseRulesetCode(m[1]);
    // Only at a word's start (not in "notbrawlonline.net/r/..." or another site's path).
    if (!code || (start > 0 && /[\p{L}\p{N}_.\-/@:]/u.test(text[start - 1]))) {
      continue;
    }
    if (start > at) {
      out.push({ text: text.slice(at, start) });
    }
    out.push({ text: m[0], code });
    at = start + m[0].length;
  }
  if (at < text.length || out.length === 0) {
    out.push({ text: text.slice(at) });
  }
  return out;
}

/** The code of what was typed or pasted for a ruleset: its code or its whole link; null for anything else. */
export function parseRulesetRef(input: string): string | null {
  const typed = input.normalize("NFKC").trim();
  return parseRulesetCode(typed) ?? parseRulesetCode(new RegExp(`^${LINK}$`, "iu").exec(typed)?.[1] ?? "");
}
