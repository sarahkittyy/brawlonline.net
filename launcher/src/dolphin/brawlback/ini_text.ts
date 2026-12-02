// Dolphin's ini files as text: single values and whole sections read and changed in place, every
// other line kept as it is (Brawlback's Dolphin keeps settings of its own in the same files).

/** The `[Section] Key = value` lines of an ini, changed or added in place; everything else is kept. */
export function setIniValues(contents: string, values: Record<string, Record<string, string>>): string {
  const newline = contents.includes("\r\n") ? "\r\n" : "\n";
  const lines = contents.length > 0 ? contents.split(/\r?\n/) : [];
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  for (const [section, keys] of Object.entries(values)) {
    const header = `[${section}]`;
    let start = lines.findIndex((line) => line.trim().toLowerCase() === header.toLowerCase());
    if (start < 0) {
      if (lines.length > 0 && lines[lines.length - 1].trim() !== "") {
        lines.push("");
      }
      lines.push(header);
      start = lines.length - 1;
    }
    for (const [key, value] of Object.entries(keys)) {
      let end = lines.findIndex((line, index) => index > start && /^\s*\[.*\]\s*$/.test(line));
      if (end < 0) {
        end = lines.length;
      }
      const at = lines.findIndex(
        (line, index) =>
          index > start &&
          index < end &&
          line.split("=")[0].trim().toLowerCase() === key.toLowerCase() &&
          line.includes("="),
      );
      if (at >= 0) {
        lines[at] = `${key} = ${value}`;
      } else {
        lines.splice(end, 0, `${key} = ${value}`);
      }
    }
  }
  return lines.join(newline) + newline;
}

/** One `[Section] Key` of an ini, or null. */
export function readIniValue(contents: string, section: string, key: string): string | null {
  let inSection = false;
  for (const line of contents.split(/\r?\n/)) {
    const header = /^\s*\[(.*)\]\s*$/.exec(line);
    if (header) {
      inSection = header[1].toLowerCase() === section.toLowerCase();
    } else if (inSection) {
      const at = line.indexOf("=");
      if (at > 0 && line.slice(0, at).trim().toLowerCase() === key.toLowerCase()) {
        return line.slice(at + 1).trim();
      }
    }
  }
  return null;
}

const HEADER = /^\s*\[(.*)\]\s*$/;

/** The lines of one `[Section]` (without its header and blank lines), or null when the ini has none. */
export function readIniSection(contents: string, section: string): string[] | null {
  let body: string[] | null = null;
  let inSection = false;
  for (const line of contents.split(/\r?\n/)) {
    const header = HEADER.exec(line);
    if (header) {
      inSection = header[1].toLowerCase() === section.toLowerCase();
      if (inSection) {
        body = body ?? [];
      }
    } else if (inSection && line.trim() !== "") {
      body?.push(line);
    }
  }
  return body;
}

/** One `[Section]` given these lines instead of its own (added when the ini has none; `null` takes it out). */
export function setIniSection(contents: string, section: string, body: string[] | null): string {
  const newline = contents.includes("\r\n") ? "\r\n" : "\n";
  const lines = contents.length > 0 ? contents.split(/\r?\n/) : [];
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  const kept: string[] = [];
  let inSection = false;
  for (const line of lines) {
    const header = HEADER.exec(line);
    if (header) {
      inSection = header[1].toLowerCase() === section.toLowerCase();
    }
    if (!inSection) {
      kept.push(line);
    }
  }
  if (body) {
    kept.push(`[${section}]`, ...body);
  }
  return kept.length > 0 ? kept.join(newline) + newline : "";
}
