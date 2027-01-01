import React, { useState } from "react";

import { WithRulesetLinks } from "@/components/ruleset_link/ruleset_link";

import styles from "./social.module.css";

/** A web address in a message: http(s)://, www. or discord.gg/, up to the next space. */
const LINK_RE = /(?:https?:\/\/|www\.|discord\.gg\/)[^\s<>"]+/gi;

export type ChatSegment = { text: string; url?: string };

/**
 * A message cut into plain text and links. A link drops the punctuation a sentence puts after it
 * ("see discord.gg/abc." links discord.gg/abc), and a closing bracket it has no opening one for.
 * Only http and https addresses are links; a bare www. or discord.gg/ one opens as https.
 */
export function chatSegments(text: string): ChatSegment[] {
  const out: ChatSegment[] = [];
  let at = 0;
  for (const m of text.matchAll(LINK_RE)) {
    const start = m.index ?? 0;
    // Only at a word's start (not the "www." in "awww.").
    if (start > 0 && /[\p{L}\p{N}_.]/u.test(text[start - 1])) {
      continue;
    }
    let link = m[0];
    for (;;) {
      const trimmed = link.replace(/[.,!?;:'*~]+$/, "");
      const unopened = /\)$/.test(trimmed) && !trimmed.includes("(") ? trimmed.slice(0, -1) : trimmed;
      if (unopened === link) {
        break;
      }
      link = unopened;
    }
    const href = /^https?:\/\//i.test(link) ? link : `https://${link}`;
    let url: URL | null = null;
    try {
      url = new URL(href);
    } catch {
      url = null;
    }
    if (!url || (url.protocol !== "http:" && url.protocol !== "https:") || !url.hostname.includes(".")) {
      continue;
    }
    if (start > at) {
      out.push({ text: text.slice(at, start) });
    }
    out.push({ text: link, url: url.href });
    at = start + link.length;
  }
  if (at < text.length || out.length === 0) {
    out.push({ text: text.slice(at) });
  }
  return out;
}

/** A link to an image file: its path ends as one (whatever comes after a "?", as in Discord's links). */
export function isImageLink(url: string): boolean {
  try {
    return /\.(?:png|jpe?g|gif|webp|avif)$/i.test(new URL(url).pathname);
  } catch {
    return false;
  }
}

/**
 * A DM's or a notification's text: web addresses open in the browser, ruleset links are the rulesets' names. With
 * `images` (an admin's notification only: loading one tells its server this computer's address), links to images are
 * the images.
 */
export const LinkedText = ({ text, images = false }: { text: string; images?: boolean }) => (
  <WithRulesetLinks text={text} renderPlain={(t) => <WebLinks text={t} images={images} />} />
);

const WebLinks = ({ text, images }: { text: string; images: boolean }) => (
  <>
    {chatSegments(text).map((s, i) =>
      s.url ? (
        <WebLink key={i} url={s.url} text={s.text} image={images && isImageLink(s.url)} />
      ) : (
        <React.Fragment key={i}>{s.text}</React.Fragment>
      ),
    )}
  </>
);

const WebLink = ({ url, text, image }: { url: string; text: string; image: boolean }) => {
  // An image that doesn't load stays the link it was written as.
  const [failed, setFailed] = useState(false);
  const shown = image && !failed;
  return (
    <a
      className={shown ? styles.imageLink : styles.link}
      href={url}
      onClick={(e) => {
        e.preventDefault();
        // A drag that selected text across the link isn't a click on it.
        if (!window.getSelection()?.isCollapsed) {
          return;
        }
        window.launcher.shell.openExternal(url).catch(() => undefined);
      }}
    >
      {shown ? (
        <img src={url} alt={text} referrerPolicy="no-referrer" draggable={false} onError={() => setFailed(true)} />
      ) : (
        text
      )}
    </a>
  );
};
