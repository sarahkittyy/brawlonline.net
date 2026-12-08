import { format } from "date-fns";
import { execFile } from "node:child_process";

/**
 * The System log's display driver sources: NVIDIA (nvlddmkm: 13 "Graphics Exception", 153 "Error occurred on
 * GPUID"), AMD (amdkmdag, amdkmdap), Intel (igfx, igfxn) and Windows' own Display 4101 ("Display driver ...
 * stopped responding and has successfully recovered", a TDR). A game whose GPU is reset dies on a lost device
 * (EmissaryRecomp: vkQueueSubmit VK_ERROR_DEVICE_LOST; Dolphin: D3D "device instance has been suspended"), and
 * these say when the driver itself reset (bug report #364).
 */
const DRIVER_SOURCES = ["nvlddmkm", "amdkmdag", "amdkmdap", "igfx", "igfxn", "Display"];

/** How far back the events go, and at most how many. */
const EVENT_DAYS = 14;
const MAX_EVENTS = 200;
const WEVTUTIL_TIMEOUT_MS = 5000;

/** wevtutil's XPath query for the driver events of the last EVENT_DAYS days. */
export function driverEventsQuery(): string {
  const providers = DRIVER_SOURCES.map((name) => `@Name='${name}'`).join(" or ");
  return `*[System[Provider[${providers}] and TimeCreated[timediff(@SystemTime) <= ${EVENT_DAYS * 86400000}]]]`;
}

const unescapeXml = (text: string) =>
  text
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&#(\d+);/g, (_, code: string) => String.fromCharCode(Number(code)))
    .replace(/&amp;/g, "&");

const tag = (xml: string, regex: RegExp) => {
  const m = regex.exec(xml);
  return m ? unescapeXml(m[1]) : null;
};

/**
 * One line per event of `wevtutil qe System /f:RenderedXml` output, oldest first, times in this PC's local time
 * as the launcher's main.log has them: "2026-11-26 22:21:30 nvlddmkm 153 Error: \Device\Video3 | Error occurred
 * on GPUID: 100". The message if Windows renders one, else the event's data strings.
 */
export function driverEventLines(xml: string): string[] {
  const lines: string[] = [];
  for (const event of xml.match(/<Event[\s>][\s\S]*?<\/Event>/g) ?? []) {
    const source = tag(event, /<Provider Name='([^']*)'/) ?? "?";
    const id = tag(event, /<EventID[^>]*>(\d+)<\/EventID>/) ?? "?";
    const created = tag(event, /<TimeCreated SystemTime='([^']*)'/);
    const date = created ? new Date(created) : null;
    const when = date && !Number.isNaN(date.getTime()) ? format(date, "yyyy-MM-dd HH:mm:ss") : created ?? "?";
    const level = tag(event, /<RenderingInfo[\s\S]*?<Level>([^<]*)<\/Level>/) ?? `level ${tag(event, /<Level>(\d+)/)}`;
    const message = tag(event, /<Message>([\s\S]*?)<\/Message>/)?.trim();
    const data = [...event.matchAll(/<Data(?: [^>]*)?>([\s\S]*?)<\/Data>/g)]
      .map((m) => unescapeXml(m[1]).trim())
      .filter((d) => d !== "");
    const text = message || data.join(" | ");
    lines.push(`${when} ${source} ${id} ${level}${text ? `: ${text.replace(/\s+/g, " ")}` : ""}`);
  }
  // wevtutil reads newest first (/rd:true, so /c keeps the newest); the logs read oldest first.
  return lines.reverse();
}

/** A kernel log line from a graphics driver (amdgpu, i915/xe, nouveau, NVIDIA's NVRM, drm itself)... */
const KERNEL_GPU_DRIVER = /\b(amdgpu|radeon|i915|xe|nouveau|NVRM|drm)\b/i;
/** ...that tells of a hang, reset or fault: amdgpu's "ring gfx_0.0.0 timeout" is followed by "Process information:
 * process X pid N thread Y" (kernels since 6.10: " Process X pid N thread Y pid M"), the program whose GPU work
 * hung; then "GPU reset begin!" / "VRAM is lost". A "[gfxhub] page fault" is followed by the same Process line,
 * "in page starting at address 0x... from client ..." and the fault status lines (bug report #463, kernel 6.18:
 * only the "page fault" and "Faulty UTCL2 client ID" lines were kept, so not whose shader read the bad address). */
const KERNEL_GPU_EVENT =
  /timeout|timed out|\breset|\bfault|\bhang|guilty|\blost\b|process information|\bProcess \S.* pid \d|in page starting at address|PROTECTION_FAULT_STATUS|\b(MORE_FAULTS|WALKER_ERROR|PERMISSION_FAULTS|MAPPING_ERROR|RW):|recover|\berror|\bfail|\bXid\b/i;

/**
 * The graphics driver's hang/reset/fault lines of journalctl's (or dmesg's) kernel log output, the newest
 * MAX_EVENTS, oldest first. Bug report #412 (Steam Deck): Mesa closed Dolphin with "amdgpu: The CS has cancelled
 * because the context is lost. This context is innocent." again and again, and only the kernel's lines say which
 * program's GPU work hung the GPU.
 */
export function kernelGpuEventLines(text: string): string[] {
  const lines = text
    .split(/\r?\n/)
    .map((line) => line.trimEnd())
    .filter((line) => KERNEL_GPU_DRIVER.test(line) && KERNEL_GPU_EVENT.test(line));
  return lines.slice(-MAX_EVENTS);
}

const runText = (file: string, args: string[]) =>
  new Promise<string>((resolve, reject) => {
    execFile(file, args, { timeout: WEVTUTIL_TIMEOUT_MS, maxBuffer: 64 * 1024 * 1024 }, (err, stdout) =>
      err && !stdout ? reject(err) : resolve(stdout),
    );
  });

/** The text of gpu-driver-events.txt in a Linux logs zip: the kernel log's GPU driver events; never rejects. */
export async function kernelGpuEventsText(): Promise<string> {
  const header =
    `Graphics driver hangs, resets and faults in the kernel log, the last ${EVENT_DAYS} days (local time). ` +
    `amdgpu "ring ... timeout" + "Process information" = the program whose GPU work hung; ` +
    `"GPU reset" = the driver reset the GPU (Mesa then closes OpenGL programs: "context is lost").\n\n`;
  const sources: [string, string[]][] = [
    // Every boot's kernel messages (--dmesg would be this boot's only); readable by the wheel group (SteamOS' deck).
    [
      "journalctl",
      ["_TRANSPORT=kernel", `--since=-${EVENT_DAYS}d`, "--no-pager", "-q", "-o", "short-iso", "--no-hostname"],
    ],
    // This boot's only, where there is no journal or it can't be read.
    ["dmesg", ["--time-format", "iso"]],
  ];
  const failures: string[] = [];
  for (const [file, args] of sources) {
    try {
      const text = await runText(file, args);
      if (text.trim() === "") {
        failures.push(`${file}: nothing (no permission to read the kernel log?)`);
        continue;
      }
      const lines = kernelGpuEventLines(text);
      return `${header}${file}:\n${lines.length > 0 ? lines.join("\n") : "none"}\n`;
    } catch (err) {
      failures.push(`${file} failed: ${err instanceof Error ? err.message : String(err)}`);
    }
  }
  return `${header}${failures.join("\n")}\n`;
}

/** The text of gpu-driver-events.txt in a logs zip; never rejects. */
export function driverEventsText(): Promise<string> {
  const header =
    `Display driver events in the Windows System log, the last ${EVENT_DAYS} days (local time). ` +
    `Display 4101 = the driver stopped responding and Windows reset it (TDR); ` +
    `nvlddmkm 13/153, amdkmdag, igfx = the driver's own errors.\n\n`;
  return new Promise((resolve) => {
    execFile(
      "wevtutil",
      ["qe", "System", `/q:${driverEventsQuery()}`, "/f:RenderedXml", `/c:${MAX_EVENTS}`, "/rd:true"],
      { timeout: WEVTUTIL_TIMEOUT_MS, windowsHide: true, maxBuffer: 16 * 1024 * 1024 },
      (err, stdout) => {
        if (err) {
          resolve(`${header}wevtutil failed: ${err.message}\n`);
          return;
        }
        const lines = driverEventLines(stdout);
        resolve(`${header}${lines.length > 0 ? lines.join("\n") : "none"}\n`);
      },
    );
  });
}
